import Foundation
import OpenLessShared
import UIKit

/// Dual-mode voice orchestrator owned by `KeyboardViewController`.
///
/// Supports two first-class user-selectable capture modes:
/// - **Mode B (`webViewOnDemand`, default)**: Zero-jump capture inside the keyboard extension
///   using `WebViewAudioCapture` + on-device `KeyboardAudioRecognizer`.
/// - **Mode A (`pipOnDemand`)**: Main-app PiP keep-alive + on-demand recording over App Group
///   `Mailbox` & Darwin notifications; jumps ONCE only when the main app fails to ACK within
///   `VoiceJumpPolicy.warmAckTimeoutSeconds`, then auto-returns to the host app.
@MainActor
final class KeyboardVoiceController {
  struct Callbacks {
    var onPhaseChanged: (VoicePhase, Bool, Bool) -> Void
    var onLevelChanged: (Float) -> Void
    var onElapsedChanged: (Double) -> Void
    var onPartialTranscript: (String) -> Void
    var onInsertText: (String, InputTarget?) -> Bool
    var onNotice: (String) -> Void
    var onCapabilitiesUpdated: (KeyboardVoiceCapabilities?) -> Void
    var onOpenURL: (URL, @escaping @MainActor (Bool) -> Void) -> Void
    var currentTarget: () -> InputTarget?
  }

  private(set) var phase: VoicePhase = .inactive
  private(set) var hasActiveSession = false
  private(set) var captureReady = false
  private(set) var activeMode: VoiceCaptureMode = .webViewOnDemand

  private var callbacks: Callbacks
  private weak var hostController: UIInputViewController?
  private var mailbox: Mailbox?
  private var stateObserver: MailboxObserver?

  // Mode B (WebView on-demand)
  private let webViewCapture = WebViewAudioCapture()
  private var localRecognizer: (any KeyboardAudioRecognizer)?
  private var localSessionID: UUID?
  private var localTarget: InputTarget?
  private var localIntent: KeyboardVoiceIntent?
  private var localCapabilities: KeyboardVoiceCapabilities?
  private var localStopTask: Task<Void, Never>?

  // Mode B optional Host-App polish/translation bridge
  private var transcriptSessionID: UUID?
  private var transcriptRawText: String?
  private var transcriptTarget: InputTarget?
  private var transcriptAcked = false
  private var transcriptAckTask: Task<Void, Never>?
  private var transcriptTimeoutTask: Task<Void, Never>?

  // Mode A (PiP + Main App on-demand)
  private var remoteSessionID: UUID?
  private var remoteTarget: InputTarget?
  private var remoteAcked = false
  private var remoteColdStartGraceUntil: Date?
  private var warmAckTask: Task<Void, Never>?
  private var remoteWatchdogTask: Task<Void, Never>?
  private var lastClaimedInsertionID: UUID?
  private var remoteProgress = KeyboardVoiceProgress()

  init(callbacks: Callbacks) {
    self.callbacks = callbacks
    wireWebViewCallbacks()
  }

  func attach(controller: UIInputViewController, mailbox: Mailbox?) {
    hostController = controller
    updateMailbox(mailbox)
  }

  func updateMailbox(_ mailbox: Mailbox?) {
    self.mailbox = mailbox
    if mailbox != nil {
      stateObserver = MailboxObserver(name: SharedContainer.voiceStateNotification) { [weak self] in
        self?.refreshFromHost()
      }
      refreshFromHost()
    } else {
      stateObserver = nil
    }
  }

  func handleKeyboardWillAppear(in hostView: UIView, mode: VoiceCaptureMode, hasFullAccess: Bool) {
    if hasFullAccess && mode == .webViewOnDemand {
      webViewCapture.prepareShell(in: hostView)
    } else {
      webViewCapture.teardown()
    }
    refreshFromHost()
  }

  func handleModeChanged(_ mode: VoiceCaptureMode, hostView: UIView?, hasFullAccess: Bool) {
    guard !phase.isBusy else { return }
    if mode == .webViewOnDemand, let hostView, hasFullAccess {
      webViewCapture.prepareShell(in: hostView)
    } else if mode == .pipOnDemand {
      webViewCapture.teardown()
    }
  }

  func handleKeyboardWillDisappear() {
    if activeMode == .webViewOnDemand && hasActiveSession {
      cancel()
    }
    webViewCapture.teardown()
  }

  func handleMemoryWarning() {
    if !webViewCapture.isCapturing {
      webViewCapture.teardown()
    }
  }

  // MARK: - Voice Entry Points

  func start(
    mode: VoiceCaptureMode,
    language: KeyboardLanguage,
    intent: KeyboardVoiceIntent,
    capabilities: KeyboardVoiceCapabilities?,
    target: InputTarget?,
    hasFullAccess: Bool,
    hostView: UIView
  ) {
    guard hasFullAccess else {
      callbacks.onNotice("请先在系统设置中开启键盘「允许完全访问」。")
      return
    }
    guard !phase.isBusy else { return }

    activeMode = mode
    switch mode {
    case .webViewOnDemand:
      localIntent = intent
      localCapabilities = capabilities
      startModeBWebView(language: language, target: target, hostView: hostView)
    case .pipOnDemand:
      startModeAPiP(intent: intent, capabilities: capabilities, target: target)
    }
  }

  func stop() {
    guard hasActiveSession else { return }
    switch activeMode {
    case .webViewOnDemand:
      stopModeBWebView()
    case .pipOnDemand:
      stopModeAPiP()
    }
  }

  func cancel() {
    switch activeMode {
    case .webViewOnDemand:
      cancelModeBWebView()
    case .pipOnDemand:
      cancelModeAPiP()
    }
  }

  func sendVocabularyDecision(_ decision: VocabularyDecision) {
    guard let mailbox else { return }
    let command = VoiceIPCCommand(action: .vocabularyDecision, vocabularyDecision: decision)
    try? mailbox.set(command, for: VoiceIPCCommand.mailboxKey)
    SharedContainer.post(SharedContainer.voiceCommandNotification)
  }

  // MARK: - Mode B: WKWebView On-Demand Capture (Default, Zero Jump)

  private func wireWebViewCallbacks() {
    webViewCapture.onStarted = { [weak self] in
      guard let self, self.activeMode == .webViewOnDemand, self.localSessionID != nil else { return }
      self.captureReady = true
      self.setPhase(.recording)
    }

    webViewCapture.onAudioChunk = { [weak self] pcm, rms, elapsedMs in
      guard let self, self.activeMode == .webViewOnDemand, self.localSessionID != nil else { return }
      if !self.captureReady {
        self.captureReady = true
        self.setPhase(.recording)
      }
      self.callbacks.onLevelChanged(rms)
      self.callbacks.onElapsedChanged(Double(elapsedMs) / 1000.0)
      self.localRecognizer?.appendPCM(pcm)
    }

    webViewCapture.onFailure = { [weak self] message in
      guard let self, self.activeMode == .webViewOnDemand, self.localSessionID != nil else { return }
      self.failLocalSession(message)
    }
  }

  private func startModeBWebView(language: KeyboardLanguage, target: InputTarget?, hostView: UIView) {
    localStopTask?.cancel(); localStopTask = nil
    let sessionID = UUID()
    localSessionID = sessionID
    localTarget = target
    hasActiveSession = true
    captureReady = false
    callbacks.onElapsedChanged(0)
    setPhase(.starting)
    callbacks.onPartialTranscript("")

    let recognizer = KeyboardSpeechRecognizerFactory.make()
    localRecognizer = recognizer

    Task { @MainActor [weak self] in
      guard let self, self.localSessionID == sessionID else { return }
      do {
        try await recognizer.start(
          localeIdentifier: language.locale,
          onPartial: { [weak self] partial in
            guard let self, self.localSessionID == sessionID else { return }
            self.callbacks.onPartialTranscript(partial)
          },
          onFailure: { [weak self] message in
            guard let self, self.localSessionID == sessionID else { return }
            self.failLocalSession(message)
          }
        )
        guard self.localSessionID == sessionID else {
          await recognizer.cancel()
          return
        }
        self.webViewCapture.start(in: hostView)
      } catch {
        guard self.localSessionID == sessionID else { return }
        self.failLocalSession(error.localizedDescription)
      }
    }
  }

  private func stopModeBWebView() {
    guard let sessionID = localSessionID, localStopTask == nil else { return }
    setPhase(.processing)
    let target = localTarget

    localStopTask = Task { @MainActor [weak self] in
      guard let self else { return }
      await self.webViewCapture.stopAndDrain()
      guard self.localSessionID == sessionID else { return }

      let recognizer = self.localRecognizer
      self.localRecognizer = nil
      do {
        let text = try await recognizer?.finish() ?? ""
        guard self.localSessionID == sessionID else { return }
        let intent = self.localIntent
        let caps = self.localCapabilities
        guard !text.isEmpty else {
          self.finishLocalSession()
          self.callbacks.onNotice("未识别到语音内容，请重试。")
          return
        }
        let needsCoreProcessing = self.mailbox != nil && (
          (intent?.kind ?? .dictation) != .dictation
            || (intent?.stylePackID ?? "builtin.raw") != "builtin.raw"
        )
        if needsCoreProcessing, let intent {
          self.startTranscriptProcessing(
            sessionID: sessionID,
            rawText: text,
            target: target,
            intent: intent,
            capabilities: caps
          )
        } else {
          self.finishLocalSession()
          _ = self.callbacks.onInsertText(text, target)
        }
      } catch {
        guard self.localSessionID == sessionID else { return }
        self.failLocalSession(error.localizedDescription)
      }
    }
  }

  private func cancelModeBWebView() {
    cancelPendingTranscriptProcessing()
    localStopTask?.cancel(); localStopTask = nil
    localSessionID = nil
    localTarget = nil
    localIntent = nil
    localCapabilities = nil
    webViewCapture.cancel()
    let recognizer = localRecognizer
    localRecognizer = nil
    if let recognizer {
      Task { @MainActor in await recognizer.cancel() }
    }
    hasActiveSession = false
    captureReady = false
    callbacks.onLevelChanged(0)
    callbacks.onElapsedChanged(0)
    callbacks.onPartialTranscript("")
    setPhase(.inactive)
  }

  private func finishLocalSession() {
    cancelPendingTranscriptProcessing()
    localStopTask = nil
    localSessionID = nil
    localTarget = nil
    localIntent = nil
    localCapabilities = nil
    hasActiveSession = false
    captureReady = false
    callbacks.onLevelChanged(0)
    callbacks.onElapsedChanged(0)
    callbacks.onPartialTranscript("")
    setPhase(.inactive)
  }

  private func startTranscriptProcessing(
    sessionID: UUID,
    rawText: String,
    target: InputTarget?,
    intent: KeyboardVoiceIntent,
    capabilities: KeyboardVoiceCapabilities?
  ) {
    guard let mailbox else {
      finishLocalSession()
      _ = callbacks.onInsertText(rawText, target)
      return
    }
    localStopTask = nil
    localSessionID = nil
    localTarget = nil
    localIntent = nil
    localCapabilities = nil
    transcriptSessionID = sessionID
    transcriptRawText = rawText
    transcriptTarget = target
    transcriptAcked = false
    hasActiveSession = true
    captureReady = false
    callbacks.onLevelChanged(0)
    setPhase(.processing)

    let command = VoiceIPCCommand(
      action: .processTranscript,
      sessionID: sessionID,
      target: target,
      intent: intent,
      capabilityRevision: capabilities?.revision,
      rawText: rawText
    )
    do {
      try mailbox.set(command, for: VoiceIPCCommand.mailboxKey)
      SharedContainer.post(SharedContainer.voiceCommandNotification)
    } catch {
      finishTranscriptFallback(notice: nil)
      return
    }

    transcriptAckTask?.cancel()
    transcriptAckTask = Task { @MainActor [weak self] in
      try? await Task.sleep(for: .milliseconds(550))
      guard !Task.isCancelled, let self,
            self.transcriptSessionID == sessionID, !self.transcriptAcked else { return }
      self.refreshFromHost()
      guard self.transcriptSessionID == sessionID, !self.transcriptAcked else { return }
      self.finishTranscriptFallback(notice: "后台未唤醒，已插入原文；开启画中画可自动润色。")
    }

    transcriptTimeoutTask?.cancel()
    transcriptTimeoutTask = Task { @MainActor [weak self] in
      try? await Task.sleep(for: .seconds(20))
      guard !Task.isCancelled, let self, self.transcriptSessionID == sessionID else { return }
      self.finishTranscriptFallback(notice: "润色超时，已保留原文。")
    }
  }

  private func cancelPendingTranscriptProcessing() {
    transcriptAckTask?.cancel(); transcriptAckTask = nil
    transcriptTimeoutTask?.cancel(); transcriptTimeoutTask = nil
    transcriptSessionID = nil
    transcriptRawText = nil
    transcriptTarget = nil
    transcriptAcked = false
  }

  private func finishTranscriptFallback(notice: String?) {
    let rawText = transcriptRawText
    let target = transcriptTarget
    cancelPendingTranscriptProcessing()
    hasActiveSession = false
    callbacks.onPartialTranscript("")
    callbacks.onElapsedChanged(0)
    setPhase(.inactive)
    if let rawText, !rawText.isEmpty {
      _ = callbacks.onInsertText(rawText, target)
    }
    if let notice {
      callbacks.onNotice(notice)
    }
  }

  private func failLocalSession(_ message: String) {
    cancelModeBWebView()
    setPhase(.error)
    callbacks.onNotice(message)
    setPhase(.inactive)
  }

  // MARK: - Mode A: PiP Keep-Alive + Main App On-Demand Recording

  private func startModeAPiP(
    intent: KeyboardVoiceIntent,
    capabilities: KeyboardVoiceCapabilities?,
    target: InputTarget?
  ) {
    guard let mailbox else {
      callbacks.onNotice("共享存储不可用，请检查键盘「允许完全访问」。")
      return
    }
    warmAckTask?.cancel(); warmAckTask = nil
    remoteWatchdogTask?.cancel(); remoteWatchdogTask = nil
    remoteProgress.reset()

    let sessionID = UUID()
    remoteSessionID = sessionID
    remoteTarget = target
    remoteAcked = false
    // Give the initial Darwin warm-ACK path room before the watchdog can treat an older snapshot as a miss.
    remoteColdStartGraceUntil = Date().addingTimeInterval(VoiceJumpPolicy.warmAckTimeoutSeconds + 0.6)
    hasActiveSession = true
    captureReady = false
    callbacks.onElapsedChanged(0)
    setPhase(.starting)
    callbacks.onPartialTranscript("")

    let command = VoiceIPCCommand(
      action: .start,
      sessionID: sessionID,
      target: target,
      intent: intent,
      capabilityRevision: capabilities?.revision
    )
    do {
      try mailbox.set(command, for: VoiceIPCCommand.mailboxKey)
    } catch {
      resetRemoteSession()
      callbacks.onNotice("无法发送录音指令，请重试。")
      return
    }

    // Step 1: Always attempt zero-jump background start via Darwin notification first.
    SharedContainer.post(SharedContainer.voiceCommandNotification)

    // Step 2: Only if main app does NOT ACK within warmAckTimeoutSeconds (450 ms)
    // do we perform a single cold-start jump to activate PiP & auto-return.
    warmAckTask = Task { @MainActor [weak self] in
      let delayMs = Int(VoiceJumpPolicy.warmAckTimeoutSeconds * 1000)
      do { try await Task.sleep(for: .milliseconds(delayMs)) } catch { return }
      guard let self, self.remoteSessionID == sessionID else { return }

      // Re-check shared snapshot before jumping in case Darwin notification was coalesced.
      self.refreshFromHost()
      guard self.remoteSessionID == sessionID else { return }

      let acknowledgedID = self.remoteAcked ? sessionID : nil
      guard VoiceJumpPolicy.shouldOpenHostApp(
        mode: .pipOnDemand,
        requestedSessionID: sessionID,
        acknowledgedSessionID: acknowledgedID,
        warmAckTimedOut: true
      ) else { return }

      let hostBundleID = self.hostController.flatMap { HostAppResolver.resolveCurrentHostBundleID(for: $0) }
      let deepLink = VoiceStartDeepLink(
        sessionID: sessionID,
        hostBundleID: hostBundleID,
        intent: intent,
        mode: .pipOnDemand
      )
      guard let url = deepLink.makeURL() else {
        self.resetRemoteSession()
        self.callbacks.onNotice("无法启动主应用，请手动打开 OpenLess。")
        return
      }
      self.remoteColdStartGraceUntil = Date().addingTimeInterval(VoiceJumpPolicy.coldStartGraceSeconds)
      self.startRemoteWatchdog(for: sessionID)
      self.callbacks.onOpenURL(url) { [weak self] opened in
        guard let self, self.remoteSessionID == sessionID, !opened, !self.remoteAcked else { return }
        self.resetRemoteSession()
        self.callbacks.onNotice("无法启动主应用，请手动打开 OpenLess。")
      }
    }

    startRemoteWatchdog(for: sessionID)
  }

  private func stopModeAPiP() {
    guard let sessionID = remoteSessionID, let mailbox else { return }
    warmAckTask?.cancel(); warmAckTask = nil
    remoteProgress.stopped(session: sessionID)
    setPhase(.processing)

    let command = VoiceIPCCommand(action: .stop, sessionID: sessionID, target: remoteTarget)
    try? mailbox.set(command, for: VoiceIPCCommand.mailboxKey)
    SharedContainer.post(SharedContainer.voiceCommandNotification)
  }

  private func cancelModeAPiP() {
    let sessionID = remoteSessionID
    resetRemoteSession()
    if let sessionID, let mailbox {
      let command = VoiceIPCCommand(action: .cancel, sessionID: sessionID)
      try? mailbox.set(command, for: VoiceIPCCommand.mailboxKey)
      SharedContainer.post(SharedContainer.voiceCommandNotification)
    }
  }

  private func resetRemoteSession() {
    warmAckTask?.cancel(); warmAckTask = nil
    remoteWatchdogTask?.cancel(); remoteWatchdogTask = nil
    remoteSessionID = nil
    remoteTarget = nil
    remoteAcked = false
    remoteColdStartGraceUntil = nil
    remoteProgress.reset()
    hasActiveSession = false
    captureReady = false
    callbacks.onLevelChanged(0)
    callbacks.onElapsedChanged(0)
    callbacks.onPartialTranscript("")
    setPhase(.inactive)
  }

  private func startRemoteWatchdog(for sessionID: UUID) {
    remoteWatchdogTask?.cancel()
    remoteWatchdogTask = Task { @MainActor [weak self] in
      while !Task.isCancelled {
        do { try await Task.sleep(for: .seconds(1)) } catch { return }
        guard let self, self.remoteSessionID == sessionID else { return }

        if self.remoteProgress.expired(session: sessionID) {
          self.resetRemoteSession()
          self.callbacks.onNotice("语音处理超时，请重试。")
          return
        }

        let now = Date()
        if let grace = self.remoteColdStartGraceUntil, now < grace {
          self.refreshFromHost()
          continue
        }

        guard let snapshot = try? self.mailbox?.value(VoiceHostSnapshot.self, for: VoiceHostSnapshot.mailboxKey) else {
          continue
        }

        if snapshot.sessionID == sessionID {
          if !snapshot.isFresh(now: now, maxAge: VoiceJumpPolicy.activeSessionStaleSeconds) && snapshot.phase.isBusy {
            self.resetRemoteSession()
            self.callbacks.onNotice("后台语音连接已中断，请重试。")
            return
          }
        } else if !self.remoteAcked {
          // Cold start never landed after grace elapsed.
          self.resetRemoteSession()
          self.callbacks.onNotice("未能连接到 OpenLess 主应用，请重试。")
          return
        }
      }
    }
  }

  func refreshFromHost() {
    guard let mailbox else { return }

    if let capabilities = try? mailbox.value(
      KeyboardVoiceCapabilities.self, for: VoiceHostSnapshot.capabilitiesMailboxKey
    ), capabilities.isValid {
      callbacks.onCapabilitiesUpdated(capabilities)
    }

    guard let snapshot = try? mailbox.value(VoiceHostSnapshot.self, for: VoiceHostSnapshot.mailboxKey) else {
      return
    }

    // Handle Mode B post-ASR transcript processing response from awake Host App.
    if let pendingTranscriptID = transcriptSessionID, snapshot.sessionID == pendingTranscriptID {
      if snapshot.phase == .processing {
        transcriptAcked = true
        transcriptAckTask?.cancel(); transcriptAckTask = nil
      }
      if let insertionID = snapshot.insertionID, insertionID != lastClaimedInsertionID {
        let targetOverride = transcriptTarget
        if claimAndInsert(insertionID: insertionID, expectedSession: pendingTranscriptID, fallbackTarget: targetOverride) {
          lastClaimedInsertionID = insertionID
          cancelPendingTranscriptProcessing()
          hasActiveSession = false
          callbacks.onPartialTranscript("")
          callbacks.onElapsedChanged(0)
          setPhase(.inactive)
          return
        }
      }
      if snapshot.phase == .error {
        finishTranscriptFallback(notice: snapshot.errorMessage ?? "润色失败，已保留原文。")
        return
      }
      if snapshot.phase == .done {
        finishTranscriptFallback(notice: nil)
        return
      }
    }

    // Attempt to claim any pending insertion belonging to our active remote session (or fresh handoff).
    if let insertionID = snapshot.insertionID, insertionID != lastClaimedInsertionID {
      if claimAndInsert(insertionID: insertionID, expectedSession: remoteSessionID) {
        lastClaimedInsertionID = insertionID
      }
    }

    // Adopt remote session state when Mode A is active (or recovering a cold-start session after extension reload).
    if let currentSession = remoteSessionID {
      guard snapshot.sessionID == currentSession else { return }
      remoteAcked = true
      warmAckTask?.cancel(); warmAckTask = nil
      applyHostSnapshot(snapshot)
    } else if activeMode == .pipOnDemand,
      let hostSession = snapshot.sessionID,
      snapshot.phase.isBusy,
      snapshot.isFresh(maxAge: VoiceJumpPolicy.coldStartGraceSeconds)
    {
      // Extension process may have been recycled by iOS while returning from cold start.
      remoteSessionID = hostSession
      remoteAcked = true
      hasActiveSession = true
      startRemoteWatchdog(for: hostSession)
      applyHostSnapshot(snapshot)
    }
  }

  private func applyHostSnapshot(_ snapshot: VoiceHostSnapshot) {
    let projected = remoteProgress.phase(snapshot.phase, session: snapshot.sessionID)
    captureReady = snapshot.captureReady
    if !snapshot.partialText.isEmpty {
      callbacks.onPartialTranscript(snapshot.partialText)
    }
    if projected == .recording {
      callbacks.onLevelChanged(snapshot.level)
      callbacks.onElapsedChanged(Double(snapshot.elapsedMs) / 1000.0)
    } else {
      callbacks.onLevelChanged(0)
    }

    switch projected {
    case .starting, .recording, .processing, .awaitingInsertion:
      hasActiveSession = true
      setPhase(projected)
    case .done:
      if let insertionID = snapshot.insertionID, insertionID != lastClaimedInsertionID {
        if claimAndInsert(insertionID: insertionID, expectedSession: snapshot.sessionID) {
          lastClaimedInsertionID = insertionID
        }
      } else if let sessionID = snapshot.sessionID,
        let pending = (try? mailbox?.pendingInsertions())?.first(where: {
          $0.sessionID == sessionID && $0.state == .pending && $0.id != lastClaimedInsertionID
        })
      {
        if claimAndInsert(insertionID: pending.id, expectedSession: sessionID) {
          lastClaimedInsertionID = pending.id
        }
      }
      resetRemoteSession()
    case .cancelled:
      resetRemoteSession()
    case .error:
      let message = snapshot.errorMessage ?? "录音失败，请重试。"
      resetRemoteSession()
      setPhase(.error)
      callbacks.onNotice(message)
      setPhase(.inactive)
    case .inactive, .ready:
      resetRemoteSession()
    }
  }

  private func claimAndInsert(insertionID: UUID, expectedSession: UUID?, fallbackTarget: InputTarget? = nil) -> Bool {
    guard let mailbox, let target = fallbackTarget ?? remoteTarget ?? callbacks.currentTarget() else { return false }
    guard let pending = try? mailbox.insertion(insertionID), pending.state == .pending else {
      return false
    }
    if let expectedSession, pending.sessionID != expectedSession {
      return false
    }
    guard let claimed = try? mailbox.claimInsertion(insertionID, target: target, allowAnyTarget: true) else {
      return false
    }
    if callbacks.onInsertText(claimed.text, target) {
      try? mailbox.acknowledgeInsertion(claimed.id)
      return true
    } else {
      try? mailbox.revokeInsertion(claimed.id)
      return false
    }
  }

  private func setPhase(_ next: VoicePhase) {
    phase = next
    callbacks.onPhaseChanged(next, hasActiveSession, captureReady)
  }
}

import Foundation
import OpenLessShared
import UIKit

/// Local seams until the shared AudioCapturePort/IPC upgrade is merged. No credentials,
/// recognizer implementation, WebKit objects or raw audio buffers live in this coordinator.
@MainActor protocol KeyboardVoiceRuntimePort: AnyObject {
  var canCaptureWebAudio: Bool { get }
  var onHostSnapshot: ((VoiceHostSnapshot) -> Void)? { get set }
  var onCapabilities: ((KeyboardVoiceCapabilities?) -> Void)? { get set }
  func attach(controller: UIInputViewController, mailbox: Mailbox?)
  func updateMailbox(_ mailbox: Mailbox?)
  func prepare(in view: UIView)
  func teardown()
  func startWeb(in view: UIView, onPCM: @escaping (Float, UInt64) -> Void,
    onFailure: @escaping (String) -> Void)
  func stopWebAndStage(sessionID: UUID) async throws
  func cancelWeb()
  func send(_ command: VoiceIPCCommand) throws
  func notifyHost()
  func refresh()
  func openHost(sessionID: UUID, intent: KeyboardVoiceIntent, processingStagedAudio: Bool,
    completion: @escaping @MainActor (Bool) -> Void)
  func claimInsertion(_ id: UUID, sessionID: UUID, target: InputTarget) throws -> InsertionRequest?
  func acknowledgeInsertion(_ id: UUID) throws
  func rejectInsertion(_ id: UUID)
  func releaseStagedAudio(sessionID: UUID)
}

/// Automatic complementary capture, with explicit host ACK/retry and one cold handoff.
/// Only final InsertionRequests reach UIKit; no timeout inserts unprocessed source text.
@MainActor final class KeyboardVoiceCoordinator {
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
  enum Route: Equatable { case webView, pipHost }
  private(set) var phase: VoicePhase = .inactive
  private(set) var hasActiveSession = false
  private(set) var captureReady = false
  private(set) var route: Route = .webView
  private let callbacks: Callbacks
  private let runtime: any KeyboardVoiceRuntimePort
  private var sessionID: UUID?
  private var target: InputTarget?
  private var intent = KeyboardVoiceIntent()
  private var capabilityRevision: UUID?
  private var receivedPCM = false
  private var hostAcknowledged = false
  private var coldHandoffAttempted = false
  private var ackTask: Task<Void, Never>?
  private var deadlineTask: Task<Void, Never>?
  private var stopTask: Task<Void, Never>?
  private var claimedInsertions: Set<UUID> = []
  private var isVisible = true

  init(callbacks: Callbacks, runtime: any KeyboardVoiceRuntimePort) {
    self.callbacks = callbacks; self.runtime = runtime
    runtime.onHostSnapshot = { [weak self] value in self?.receive(value) }
    runtime.onCapabilities = { [weak self] value in self?.callbacks.onCapabilitiesUpdated(value) }
  }
  func attach(controller: UIInputViewController, mailbox: Mailbox?) {
    runtime.attach(controller: controller, mailbox: mailbox)
  }
  func updateMailbox(_ mailbox: Mailbox?) { runtime.updateMailbox(mailbox) }
  func handleKeyboardWillAppear(in hostView: UIView, mode: VoiceCaptureMode, hasFullAccess: Bool) {
    isVisible = true
    if hasFullAccess { runtime.prepare(in: hostView) }
    runtime.refresh()
  }
  func handleModeChanged(_ mode: VoiceCaptureMode, hostView: UIView?, hasFullAccess: Bool) {
    guard !phase.isBusy, hasFullAccess, let hostView else { return }
    runtime.prepare(in: hostView)
  }
  func handleKeyboardWillDisappear() {
    isVisible = false
    if phase == .recording || (phase == .starting && !coldHandoffAttempted) { cancel() }
    runtime.teardown()
  }
  func handleMemoryWarning() { if phase != .recording && phase != .starting { runtime.teardown() } }
  func refreshFromHost() { runtime.refresh() }

  /// The legacy mode argument is accepted for source compatibility; environment health
  /// chooses capture automatically. Cloud/local recognition always uses the host provider.
  func start(mode: VoiceCaptureMode, language: KeyboardLanguage, intent: KeyboardVoiceIntent,
    capabilities: KeyboardVoiceCapabilities?, target: InputTarget?, hasFullAccess: Bool, hostView: UIView) {
    guard hasFullAccess else { callbacks.onNotice("请先在系统设置中开启键盘「允许完全访问」。"); return }
    guard !phase.isBusy, let target else { return }
    sessionID = UUID(); self.target = target; self.intent = intent
    capabilityRevision = capabilities?.revision
    receivedPCM = false; hostAcknowledged = false; coldHandoffAttempted = false
    hasActiveSession = true; captureReady = false
    callbacks.onElapsedChanged(0); callbacks.onPartialTranscript("")
    setPhase(.starting)
    if runtime.canCaptureWebAudio {
      route = .webView
      let id = sessionID
      runtime.startWeb(in: hostView, onPCM: { [weak self] level, elapsed in
        guard let self, self.sessionID == id, self.route == .webView, self.phase != .processing else { return }
        self.receivedPCM = true; self.captureReady = true
        self.setPhase(.recording)
        self.callbacks.onLevelChanged(level); self.callbacks.onElapsedChanged(Double(elapsed) / 1000)
        if elapsed >= UInt64(SharedContract.maxRecordingSeconds) * 1000 { self.stop() }
      }, onFailure: { [weak self] message in
        guard let self, self.sessionID == id else { return }
        if !self.receivedPCM { self.startHostCapture() }
        else { self.fail(message) } // Never discard captured words and silently start a different recording.
      })
      scheduleDeadline(seconds: Double(SharedContract.maxRecordingSeconds))
    } else { startHostCapture() }
  }
  private func startHostCapture() {
    guard let id = sessionID else { return }
    runtime.cancelWeb(); runtime.teardown(); route = .pipHost
    captureReady = false; setPhase(.starting)
    let command = VoiceIPCCommand(action: .start, sessionID: id, target: target,
      intent: intent, capabilityRevision: capabilityRevision)
    sendAndAwaitHost(command, staged: false)
  }
  func stop() {
    guard let id = sessionID, phase == .recording else { return }
    captureReady = false; setPhase(.processing); callbacks.onLevelChanged(0)
    if route == .pipHost {
      do {
        try runtime.send(VoiceIPCCommand(action: .stop, sessionID: id, target: target))
        runtime.notifyHost(); scheduleDeadline(seconds: 90)
      } catch { fail(error.localizedDescription) }
      return
    }
    stopTask = Task { @MainActor [weak self] in
      guard let self else { return }
      do {
        try await runtime.stopWebAndStage(sessionID: id)
        guard sessionID == id, !Task.isCancelled else { return }
        // The compatibility command carries no raw fallback text. The host bootstrap
        // reads the separate bounded staged-audio envelope before dispatching it.
        let action = VoiceIPCCommand.Action(rawValue: "processAudio") ?? .processTranscript
        let command = VoiceIPCCommand(action: action, sessionID: id, target: target,
          intent: intent, capabilityRevision: capabilityRevision)
        sendAndAwaitHost(command, staged: true)
      } catch { if sessionID == id { fail(error.localizedDescription) } }
    }
  }
  private func sendAndAwaitHost(_ command: VoiceIPCCommand, staged: Bool) {
    do { try runtime.send(command); runtime.notifyHost() }
    catch { fail(error.localizedDescription); return }
    hostAcknowledged = false
    scheduleDeadline(seconds: 90)
    ackTask?.cancel()
    ackTask = Task { @MainActor [weak self] in
      // Retry the same command ID: the host can ACK a coalesced Darwin notification
      // without running recognition twice. No raw insertion after a 550 ms sleep.
      for delay in [450, 900] {
        do { try await Task.sleep(for: .milliseconds(delay)) } catch { return }
        guard let self, self.sessionID == command.sessionID, !self.hostAcknowledged else { return }
        self.runtime.refresh()
        guard self.sessionID == command.sessionID, !self.hostAcknowledged else { return }
        self.runtime.notifyHost()
      }
      guard let self, self.sessionID == command.sessionID, !self.hostAcknowledged,
        !self.coldHandoffAttempted else { return }
      self.coldHandoffAttempted = true
      self.runtime.openHost(sessionID: command.sessionID, intent: self.intent, processingStagedAudio: staged) {
        [weak self] opened in
        guard let self, self.sessionID == command.sessionID, !opened, !self.hostAcknowledged else { return }
        self.fail("无法连接 OpenLess 完成语音处理，请打开主应用后重试。")
      }
    }
  }
  func cancel() {
    guard let id = sessionID else { return }
    runtime.cancelWeb()
    try? runtime.send(VoiceIPCCommand(action: .cancel, sessionID: id))
    runtime.notifyHost(); runtime.releaseStagedAudio(sessionID: id)
    reset()
  }
  func sendVocabularyDecision(_ decision: VocabularyDecision) {
    do { try runtime.send(VoiceIPCCommand(action: .vocabularyDecision, vocabularyDecision: decision)); runtime.notifyHost() }
    catch { callbacks.onNotice(error.localizedDescription) }
  }

  private func receive(_ snapshot: VoiceHostSnapshot) {
    guard let id = sessionID, snapshot.sessionID == id else { return }
    // Host processing snapshots for this session are authoritative; they need no idle heartbeat.
    hostAcknowledged = true
    ackTask?.cancel(); ackTask = nil
    if isVisible, let insertionID = snapshot.insertionID, !claimedInsertions.contains(insertionID), let target {
      do {
        guard callbacks.currentTarget() == target else { throw ContractError.invalidTransition }
        if let request = try runtime.claimInsertion(insertionID, sessionID: id, target: target) {
          claimedInsertions.insert(request.id) // Claim precedes UIKit and survives an ACK failure.
          guard callbacks.onInsertText(request.text, request.target) else {
            runtime.rejectInsertion(request.id)
            fail("输入位置已变化，未插入语音结果。")
            return
          }
          try runtime.acknowledgeInsertion(request.id)
          runtime.releaseStagedAudio(sessionID: id)
          reset(); return
        } else {
          fail("语音结果已被处理或输入位置已变化，请检查输入框。")
          return
        }
      } catch { fail(error.localizedDescription); return }
    }
    switch snapshot.phase {
    case .recording:
      guard route == .pipHost, phase != .processing else { return }
      let enteredRecording = phase != .recording
      captureReady = snapshot.captureReady; setPhase(.recording)
      callbacks.onLevelChanged(snapshot.level)
      callbacks.onElapsedChanged(Double(snapshot.elapsedMs) / 1000)
      callbacks.onPartialTranscript(snapshot.partialText)
      if enteredRecording { scheduleDeadline(seconds: Double(SharedContract.maxRecordingSeconds)) }
    case .processing, .awaitingInsertion:
      captureReady = false; setPhase(.processing)
    case .error: fail(snapshot.errorMessage ?? "语音处理失败，请重试。")
    case .cancelled: reset()
    case .done:
      if snapshot.insertionID == nil { fail("语音处理未返回可插入的结果，请重试。") }
    default: break
    }
  }
  private func fail(_ message: String) {
    cancel()
    setPhase(.error); callbacks.onNotice(message); setPhase(.inactive)
  }
  private func reset() {
    ackTask?.cancel(); ackTask = nil
    deadlineTask?.cancel(); deadlineTask = nil
    stopTask?.cancel(); stopTask = nil
    sessionID = nil; target = nil
    hasActiveSession = false; captureReady = false
    callbacks.onLevelChanged(0); callbacks.onElapsedChanged(0); callbacks.onPartialTranscript("")
    // The durable mailbox carries the long-term dedup evidence; cap process-local IDs.
    if claimedInsertions.count > 64 { claimedInsertions.removeAll() }
    setPhase(.inactive)
  }
  private func setPhase(_ next: VoicePhase) {
    guard phase != next else { return }
    phase = next; callbacks.onPhaseChanged(next, hasActiveSession, captureReady)
  }
  private func scheduleDeadline(seconds: Double) {
    deadlineTask?.cancel()
    let id = sessionID
    deadlineTask = Task { @MainActor [weak self] in
      do { try await Task.sleep(for: .seconds(seconds)) } catch { return }
      guard let self, self.sessionID == id else { return }
      if self.phase == .recording { self.stop() }
      else { self.fail("语音处理超时，请重试。") }
    }
  }
}

import Combine
import Foundation
import OpenLessShared

/// Host orchestration is driven by commands, PCM and Core events, never idle heartbeats.
@MainActor final class VoiceSessionUseCase: ObservableObject {
  @Published private(set) var snapshot = VoiceHostSnapshot()
  private let audio: any AudioRuntimePort
  private let processing: any VoiceProcessingPort
  private let mailbox: any VoiceMailboxPort
  private var target: InputTarget?
  private var sessionID: UUID?
  private var generation = UUID()
  private var handledCommands: [UUID] = []
  private var deadline: Task<Void, Never>?
  var onFailure: ((String) -> Void)?
  var onCompletion: (() -> Void)?

  init(audio: any AudioRuntimePort, processing: any VoiceProcessingPort, mailbox: any VoiceMailboxPort) {
    self.audio = audio; self.processing = processing; self.mailbox = mailbox
    processing.onProgress = { [weak self] level, elapsed, partial in
      guard let self, self.sessionID != nil else { return }
      self.snapshot.level = level; self.snapshot.elapsedMs = elapsed
      self.snapshot.partialText = partial
      self.publish()
    }
    processing.onFailure = { [weak self] error in
      guard let self, let id = self.sessionID else { return }
      Task { @MainActor [weak self] in await self?.fail(id, error: error) }
    }
  }

  func handle(_ command: VoiceIPCCommand, stagedPCM: Data? = nil) async {
    guard !command.isExpired(), !handledCommands.contains(command.id) else { return }
    handledCommands.append(command.id)
    if handledCommands.count > 64 { handledCommands.removeFirst() }
    if let stagedPCM {
      await processAudio(stagedPCM, command: command)
      return
    }
    switch command.action {
    case .start: await start(command)
    case .stop: await stop(sessionID: command.sessionID)
    case .cancel: await cancel(sessionID: command.sessionID)
    case .processTranscript:
      guard let text = command.rawText, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
      await processTranscript(text, command: command)
    default: break // Vocabulary is owned by the content adapter; future staged commands use stagedPCM.
    }
  }

  func armKeepAlive() { audio.armKeepAlive(); snapshot.pipActive = audio.isKeepAliveActive; publish() }
  func publishCapabilities(_ value: KeyboardVoiceCapabilities) throws { try mailbox.publishCapabilities(value) }

  private func establish(_ command: VoiceIPCCommand, phase: VoicePhase) throws -> UUID {
    guard sessionID == nil else { throw ApplicationFailure.busy }
    guard let target = command.target else { throw ContractError.invalidTransition }
    if let capabilities = try mailbox.currentCapabilities() {
      guard command.capabilityRevision == nil || command.capabilityRevision == capabilities.revision,
        capabilities.allows(command.intent ?? KeyboardVoiceIntent()) else {
        throw ContractError.invalidTransition
      }
    } else {
      let intent = command.intent ?? KeyboardVoiceIntent()
      guard intent.kind == .dictation, intent.stylePackID == nil || intent.stylePackID == "builtin.raw" else {
        throw ContractError.unavailable
      }
    }
    generation = UUID()
    sessionID = command.sessionID; self.target = target
    snapshot = VoiceHostSnapshot(phase: phase, sessionID: command.sessionID,
      pipActive: audio.isKeepAliveActive, hostAlive: true, echoedIntent: command.intent)
    publish()
    scheduleDeadline(sessionID: command.sessionID, seconds: phase == .starting ? 10 : 90)
    return generation
  }

  private func start(_ command: VoiceIPCCommand) async {
    if sessionID == command.sessionID { publish(); return }
    guard audio.isAvailable else { report(command.sessionID, error: ApplicationFailure.invalidAudio); return }
    let token: UUID
    do { token = try establish(command, phase: .starting) }
    catch { report(command.sessionID, error: error); return }
    do {
      audio.armKeepAlive()
      try await processing.begin(sessionID: command.sessionID, intent: command.intent ?? KeyboardVoiceIntent())
      guard generation == token else { return }
      let processor = processing
      let id = command.sessionID
      try await audio.start { [weak self] pcm in
        if !processor.append(pcm, sessionID: id) {
          Task { @MainActor [weak self] in await self?.fail(id, error: ApplicationFailure.invalidAudio) }
        }
      }
      guard generation == token else { return }
      snapshot.captureReady = true
      snapshot.phase = .recording
      audio.display(.recording)
      publish()
      scheduleDeadline(sessionID: command.sessionID, seconds: Double(SharedContract.maxRecordingSeconds))
    } catch {
      if generation == token { await fail(command.sessionID, error: error) }
    }
  }

  func stop(sessionID id: UUID) async {
    guard sessionID == id, snapshot.phase == .recording || snapshot.phase == .starting else { return }
    let token = generation
    snapshot.phase = .processing; snapshot.captureReady = false
    audio.display(.processing); publish()
    scheduleDeadline(sessionID: id, seconds: 90)
    // Hardware release precedes network recognition, polishing and insertion.
    await audio.stopAndDrain()
    guard generation == token else { return }
    do {
      let text = try await processing.finish(sessionID: id)
      guard generation == token else { return }
      try complete(text, sessionID: id)
    } catch { if generation == token { await fail(id, error: error) } }
  }

  private func processTranscript(_ text: String, command: VoiceIPCCommand) async {
    let token: UUID
    do { token = try establish(command, phase: .processing) }
    catch { report(command.sessionID, error: error); return }
    do {
      let result = try await processing.transcript(text, sessionID: command.sessionID,
        intent: command.intent ?? KeyboardVoiceIntent())
      guard generation == token else { return }
      try complete(result, sessionID: command.sessionID)
    } catch { if generation == token { await fail(command.sessionID, error: error) } }
  }

  private func processAudio(_ pcm: Data, command: VoiceIPCCommand) async {
    let token: UUID
    do {
      guard !pcm.isEmpty, pcm.count.isMultiple(of: 2),
        pcm.count <= 32_000 * (SharedContract.maxRecordingSeconds + 1) else {
        throw ApplicationFailure.invalidAudio
      }
      token = try establish(command, phase: .processing)
    } catch { report(command.sessionID, error: error); return }
    do {
      try await processing.begin(sessionID: command.sessionID, intent: command.intent ?? KeyboardVoiceIntent())
      guard generation == token else { return }
      for offset in stride(from: 0, to: pcm.count, by: 16_000) {
        try Task.checkCancellation()
        guard generation == token else { return }
        guard processing.append(pcm.subdata(in: offset..<min(offset + 16_000, pcm.count)), sessionID: command.sessionID)
        else { throw ApplicationFailure.invalidAudio }
        await Task.yield()
      }
      let result = try await processing.finish(sessionID: command.sessionID)
      guard generation == token else { return }
      try complete(result, sessionID: command.sessionID)
    } catch { if generation == token { await fail(command.sessionID, error: error) } }
  }

  func cancel(sessionID id: UUID) async {
    guard sessionID == id else { return }
    generation = UUID(); sessionID = nil; target = nil
    deadline?.cancel(); deadline = nil
    await audio.cancel()
    await processing.cancel(sessionID: id)
    snapshot.phase = .cancelled; snapshot.captureReady = false
    audio.display(.inactive); publish()
  }

  private func complete(_ text: String, sessionID id: UUID) throws {
    guard sessionID == id, let target, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
      throw ApplicationFailure.emptyResult
    }
    let insertion = InsertionRequest(sessionID: id, target: target, text: text)
    try mailbox.storeInsertion(insertion)
    snapshot.insertionID = insertion.id; snapshot.phase = .done; snapshot.captureReady = false
    sessionID = nil; self.target = nil
    deadline?.cancel(); deadline = nil
    audio.display(.inactive); publish()
    onCompletion?()
  }
  private func fail(_ id: UUID, error: Error) async {
    guard sessionID == id else { return }
    await cancel(sessionID: id)
    report(id, error: error)
  }
  private func report(_ id: UUID, error: Error) {
    // A rejected competing command must not overwrite an active session's snapshot.
    guard sessionID == nil || sessionID == id else { return }
    snapshot.sessionID = id; snapshot.phase = .error
    snapshot.captureReady = false; snapshot.errorMessage = error.localizedDescription
    publish(); onFailure?(error.localizedDescription)
  }
  private func publish() {
    snapshot.heartbeatAt = Date(); snapshot.hostAlive = true
    snapshot.pipActive = audio.isKeepAliveActive
    do { try mailbox.publishVoice(snapshot) }
    catch { onFailure?(error.localizedDescription) }
  }
  private func scheduleDeadline(sessionID id: UUID, seconds: Double) {
    deadline?.cancel()
    deadline = Task { @MainActor [weak self] in
      do { try await Task.sleep(for: .seconds(seconds)) } catch { return }
      await self?.fail(id, error: ApplicationFailure.expired)
    }
  }
}

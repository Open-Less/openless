import Foundation
import OpenLessShared

/// Owns native request ordering. A session may have one start and one finish.
/// Cancellation bypasses both and retires the session before native cleanup.
@MainActor
final class CoreHostEventDispatcher {
  private struct SessionPayload: Decodable { let session: String }
  private struct Request: Decodable {
    let requestId: String
    let session: String
    let provider: String?
    let language: String?
    let hotwords: [String]?
    let auxiliary: Bool?
  }

  private final class Session {
    let id: UUID
    var starting = true
    var finishRequest: String?
    var inputError: Error?
    init(_ id: UUID) { self.id = id }
  }

  private nonisolated let consumePCM: @Sendable (Data, String) -> NativeAudioDisposition
  private let feedPCM: @MainActor (String, Data) throws -> Void
  private let voice: VoiceSessionUseCase
  private let core: any CoreControlPort
  private let onSyncConflictsChanged: (@MainActor (Int) -> Void)?
  private let onLocalContentChanged: (@MainActor () -> Void)?
  private let onSyncStateChanged: (@MainActor (SyncStatus) -> Void)?
  private nonisolated let coalescer: OffMainPCMCoalescer
  private var sessions: [UUID: Session] = [:]
  private var operations: [UUID: Task<Void, Never>] = [:]
  private var pendingCancels: [UUID] = []
  private var cancelRunner: Task<Void, Never>?
  private var pendingCaptureStops: [(String, UUID)] = []
  private var stopRunner: Task<Void, Never>?
  private var isClosed = false

  private(set) var scheduledFlushTaskCount = 0
  private(set) var spawnedLaneTaskCount = 0

  init(
    consumePCM: @escaping @Sendable (Data, String) -> NativeAudioDisposition,
    feedPCM: @escaping @MainActor (String, Data) throws -> Void,
    voice: VoiceSessionUseCase,
    core: any CoreControlPort,
    coalescerThresholdBytes: Int = 2_048,
    coalescerMaxTotalBytes: Int = AudioPCM.bytesPerSecond * SharedContract.maxRecordingSeconds,
    onSyncConflictsChanged: (@MainActor (Int) -> Void)? = nil,
    onLocalContentChanged: (@MainActor () -> Void)? = nil,
    onSyncStateChanged: (@MainActor (SyncStatus) -> Void)? = nil
  ) {
    self.consumePCM = consumePCM
    self.feedPCM = feedPCM
    self.voice = voice
    self.core = core
    self.onSyncConflictsChanged = onSyncConflictsChanged
    self.onLocalContentChanged = onLocalContentChanged
    self.onSyncStateChanged = onSyncStateChanged
    coalescer = OffMainPCMCoalescer(thresholdBytes: coalescerThresholdBytes, maxTotalBytes: coalescerMaxTotalBytes)
  }

  nonisolated func handleCorePCM(sessionID: String, pcm: Data) {
    guard consumePCM(pcm, sessionID) == .forwardToMain,
          coalescer.append(sessionID: sessionID, pcm: pcm) else { return }
    Task { @MainActor [weak self] in
      guard let self else { return }
      self.scheduledFlushTaskCount += 1
      self.flushPCM()
    }
  }

  func enqueueEvent(_ event: CoreHostEvent) {
    guard !isClosed else { return }
    switch event.name {
    case "partialTranscript": voice.handlePartialTranscriptEvent(event)
    case "nativeCaptureStart": voice.handleNativeCaptureStartEvent(event)
    case "local_content_changed": onLocalContentChanged?()
    case "sync_state_changed":
      if let status = try? event.decodePayload(SyncStatus.self) { onSyncStateChanged?(status) }
    case "sync_conflicts_changed":
      if let count = try? event.decodePayload(Int.self), count >= 0 { onSyncConflictsChanged?(count) }
    case "nativeTranscribeCancel":
      guard let payload = try? event.decodePayload(SessionPayload.self),
            let id = UUID(uuidString: payload.session) else { return }
      cancel(id)
    case "nativeCaptureStop", "nativeTranscribeStart", "nativeTranscribeFinish":
      guard let request = try? event.decodePayload(Request.self) else { return }
      guard let id = UUID(uuidString: request.session) else { return reject(request.requestId) }
      switch event.name {
      case "nativeCaptureStop": stopCapture(request.requestId, id)
      case "nativeTranscribeStart": start(request, id)
      default: finish(request.requestId, id)
      }
    default: break
    }
  }

  private func start(_ request: Request, _ id: UUID) {
    let auxiliary = request.auxiliary == true
    guard let provider = request.provider, sessions[id] == nil, operations[id] == nil
    else { return reject(request.requestId) }
    // Only the current foreground request can preempt history transcription.
    // The cancellation barrier below also drains its native speech session.
    if !auxiliary, voice.activeSessionID == id, let historyID = voice.activeAuxiliarySessionID {
      cancel(historyID)
    }
    guard voice.beginNativeTranscribeStart(sessionID: id, auxiliary: auxiliary)
    else { return reject(request.requestId) }
    let session = Session(id)
    sessions[id] = session
    coalescer.begin(id)
    let barrier = cancelRunner
    run(session) { [self] in
      await barrier?.value
      let accepted = await voice.startReservedTranscription(
        requestID: request.requestId, sessionID: id, provider: provider,
        language: request.language, hotwords: request.hotwords ?? [], auxiliary: auxiliary
      )
      guard sessions[id] === session else { return }
      session.starting = false
      guard accepted else {
        retire(session)
        if let queued = session.finishRequest { reject(queued) }
        return
      }
      if let queued = session.finishRequest {
        await finishNow(queued, session)
      } else {
        flushPCM()
      }
    }
  }

  private func finish(_ request: String, _ id: UUID) {
    guard let session = sessions[id], session.finishRequest == nil,
          voice.ownsNativeTranscribeSession(id) else { return reject(request) }
    session.finishRequest = request
    guard !session.starting else { return }
    run(session) { [self] in await finishNow(request, session) }
  }

  private func finishNow(_ request: String, _ session: Session) async {
    let id = session.id
    guard sessions[id] === session else { return reject(request) }
    defer { retire(session) }
    // Stop accepting callbacks before draining the tail. An Apple Speech
    // append failure must never turn a truncated transcript into success.
    do {
      if let error = session.inputError { throw error }
      if let tail = try coalescer.drain(id) {
        try feedPCM(id.uuidString.lowercased(), tail)
      }
    } catch {
      voice.preemptNativeTranscribeCancel(sessionID: id)
      await voice.finishNativeTranscribeCancel(sessionID: id)
      core.reply(requestID: request, ok: false, value: nil, error: error.localizedDescription)
      return
    }
    await voice.finishNativeTranscription(requestID: request, sessionID: id)
  }

  private func run(_ session: Session, operation: @escaping @MainActor () async -> Void) {
    let id = session.id
    spawnedLaneTaskCount += 1
    operations[id] = Task { @MainActor [self] in
      defer { operations.removeValue(forKey: id) }
      await operation()
    }
  }

  private func retire(_ session: Session) {
    guard sessions[session.id] === session else { return }
    sessions.removeValue(forKey: session.id)
    coalescer.discard(session.id)
  }

  private func cancel(_ id: UUID) {
    guard let session = sessions[id] else { return }
    retire(session)
    voice.preemptNativeTranscribeCancel(sessionID: id)
    operations[id]?.cancel()
    if session.starting, let queued = session.finishRequest { reject(queued) }
    pendingCancels.append(id)
    guard cancelRunner == nil else { return }
    cancelRunner = Task { @MainActor [self] in
      defer { cancelRunner = nil }
      while !pendingCancels.isEmpty {
        await voice.finishNativeTranscribeCancel(sessionID: pendingCancels.removeFirst())
      }
    }
  }

  private func stopCapture(_ request: String, _ id: UUID) {
    pendingCaptureStops.append((request, id))
    guard stopRunner == nil else { return }
    stopRunner = Task { @MainActor [self] in
      defer { stopRunner = nil }
      while !pendingCaptureStops.isEmpty {
        let (request, id) = pendingCaptureStops.removeFirst()
        await voice.stopNativeCapture(requestID: request, sessionID: id)
      }
    }
  }

  private func flushPCM() {
    let starting = Set(sessions.values.filter(\.starting).map(\.id))
    while let (id, data) = coalescer.takeReady(excluding: starting) {
      guard let session = sessions[id], session.inputError == nil else { continue }
      do {
        try feedPCM(id.uuidString.lowercased(), data)
      } catch {
        session.inputError = error
        coalescer.discard(id)
      }
    }
  }

  private func reject(_ request: String) {
    core.reply(requestID: request, ok: false, value: nil, error: VoiceFailure.cancelled.localizedDescription)
  }

  func close() {
    guard !isClosed else { return }
    isClosed = true
    for id in Array(sessions.keys) { cancel(id) }
    pendingCaptureStops.removeAll()
    stopRunner?.cancel()
  }

  func waitUntilIdle() async {
    while !operations.isEmpty || cancelRunner != nil || stopRunner != nil {
      for task in Array(operations.values) { await task.value }
      await cancelRunner?.value
      await stopRunner?.value
    }
  }
}

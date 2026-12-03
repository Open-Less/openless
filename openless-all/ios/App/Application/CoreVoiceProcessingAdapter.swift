import Foundation
import OpenLessShared
import os

/// Sole owner of Core's native voice callbacks once the new bootstrap is installed.
/// Both keyboard-staged PCM and PiP PCM enter Core's current provider pipeline here.
@MainActor final class CoreVoiceProcessingAdapter: VoiceProcessingPort {
  var onProgress: (@MainActor @Sendable (Float, UInt64, String) -> Void)?
  var onFailure: (@MainActor @Sendable (Error) -> Void)?
  private nonisolated let core: CoreBridge
  private let speech: NativeSpeechService
  private nonisolated let feedRoute = OSAllocatedUnfairLock<(UUID?, String?)>(initialState: (nil, nil))
  private var sessionID: UUID?
  private var beginWaiter: CheckedContinuation<Void, any Error>?
  private var finishWaiter: CheckedContinuation<String, any Error>?
  private var completedResult: Result<String, any Error>?
  private var completedSessionID: UUID?
  private var timeoutTask: Task<Void, Never>?
  private var partialText = ""
  private var nativeSessionID: String?

  init(core: CoreBridge, speech: NativeSpeechService) {
    self.core = core; self.speech = speech
    core.onEvent = { [weak self] event in self?.receive(event) }
    core.setAudioSink { [speech] id, pcm in speech.consumeFromCore(pcm, id: id) }
    core.onAudio = { [weak self] id, pcm in
      guard let self, self.nativeSessionID == id else { return }
      do { try speech.consume(pcm, id: id) }
      catch { resolve(.failure(error)) }
    }
    core.onAudioFailure = { [weak self] id, message in
      guard let self, self.nativeSessionID == id else { return }
      resolve(.failure(DeveloperError.rejected(message)))
    }
  }

  func begin(sessionID: UUID, intent: KeyboardVoiceIntent) async throws {
    guard self.sessionID == nil else { throw ApplicationFailure.busy }
    self.sessionID = sessionID; completedResult = nil; completedSessionID = nil; partialText = ""
    nativeSessionID = nil
    timeoutTask?.cancel()
    timeoutTask = Task { @MainActor [weak self] in
      do { try await Task.sleep(for: .seconds(10)) } catch { return }
      self?.resolve(.failure(ApplicationFailure.expired))
    }
    try await withCheckedThrowingContinuation { continuation in
      beginWaiter = continuation
      guard core.command(["operation": "start", "clientSessionID": sessionID.uuidString,
        "insert": false, "intent": Self.intentObject(intent)]) else {
        resolve(.failure(DeveloperError.unavailable)); return
      }
    }
  }
  nonisolated func append(_ pcm: Data, sessionID: UUID) -> Bool {
    let route = feedRoute.withLock { $0 }
    guard route.0 == sessionID, let nativeID = route.1 else { return false }
    return core.feed(pcm, session: nativeID) == 0
  }
  func finish(sessionID: UUID) async throws -> String {
    if completedSessionID == sessionID, let completedResult { return try completedResult.get() }
    guard self.sessionID == sessionID else { throw ContractError.invalidTransition }
    timeoutTask?.cancel()
    timeoutTask = Task { @MainActor [weak self] in
      do { try await Task.sleep(for: .seconds(90)) } catch { return }
      self?.resolve(.failure(ApplicationFailure.expired))
    }
    return try await withCheckedThrowingContinuation { continuation in
      finishWaiter = continuation
      if !core.command(["operation": "stop", "clientSessionID": sessionID.uuidString]) {
        resolve(.failure(DeveloperError.unavailable))
      }
    }
  }
  func transcript(_ text: String, sessionID: UUID, intent: KeyboardVoiceIntent) async throws -> String {
    struct Response: Decodable { let text: String; let translationActive: Bool? }
    let response = try JSONDecoder().decode(Response.self, from: await core.control([
      "action": "processTranscript", "rawText": text, "intent": Self.intentObject(intent)
    ]))
    if intent.kind == .translation, response.translationActive != true {
      throw DeveloperError.rejected("翻译提供商尚未就绪，请检查配置后重试。")
    }
    return response.text
  }
  func cancel(sessionID: UUID) async {
    guard self.sessionID == sessionID || completedSessionID == sessionID else { return }
    let nativeID = nativeSessionID
    if self.sessionID == sessionID { resolve(.failure(CancellationError())) }
    await speech.cancel(id: nativeID)
    self.sessionID = nil
    completedResult = nil
    completedSessionID = nil
  }

  private func receive(_ event: CoreEvent) {
    guard sessionID != nil else { return }
    if let client = event.clientSessionID, UUID(uuidString: client) != sessionID { return }
    if let id = event.sessionID {
      guard nativeSessionID == nil || nativeSessionID == id else { return }
      nativeSessionID = id
    }
    if event.kind == "nativeRequest" { native(event); return }
    switch event.kind {
    case "level": onProgress?(event.level ?? 0, event.elapsedMs ?? 0, partialText)
    case "completed":
      let text = event.result.map { $0.inserted.isEmpty ? $0.polishedText : $0.inserted } ?? ""
      resolve(text.isEmpty ? .failure(ApplicationFailure.emptyResult) : .success(text))
    case "failed": resolve(.failure(DeveloperError.rejected(event.message ?? "语音处理失败，请重试。")))
    case "cancelled": resolve(.failure(CancellationError()))
    case "abortNative": Task { [speech] in await speech.cancel(id: event.sessionID) }
    default: break
    }
  }
  private func native(_ event: CoreEvent) {
    guard let request = event.requestID, let operation = event.operation, let sessionID else { return }
    let id = event.sessionID ?? ""
    switch operation {
    case "captureStart":
      feedRoute.withLock { $0 = (sessionID, id) }
      core.reply(request)
      timeoutTask?.cancel(); timeoutTask = nil
      let waiter = beginWaiter; beginWaiter = nil; waiter?.resume()
    case "captureStop": core.reply(request) // The use case has already drained the capture port.
    case "speechStart":
      Task { [weak self] in
        guard let self else { return }
        do {
          try await speech.start(id: id, provider: event.payload?.provider ?? "sensevoice",
            preview: { [weak self] text in self?.partialText = text; self?.onProgress?(0, 0, text) },
            failed: { [weak self] message in self?.resolve(.failure(DeveloperError.rejected(message))) })
          guard self.sessionID == sessionID else {
            await speech.cancel(id: id)
            core.reply(request, error: "cancelled")
            return
          }
          core.reply(request)
        } catch { core.reply(request, error: error.localizedDescription) }
      }
    case "speechFinish":
      Task { [weak self] in
        guard let self else { return }
        do {
          let result = try await speech.finish(id: id)
          core.reply(request, value: ["text": result.text, "durationMs": result.duration])
        } catch { core.reply(request, error: error.localizedDescription) }
      }
    case "speechCancel":
      Task { [speech, core] in await speech.cancel(id: id); core.reply(request) }
    case "insert": core.reply(request, value: ["status": "verified"])
    default: core.reply(request, error: "unsupported native operation")
    }
  }
  private func resolve(_ result: Result<String, any Error>) {
    if case .failure = result, let sessionID {
      _ = core.command(["operation": "cancel", "clientSessionID": sessionID.uuidString])
    }
    timeoutTask?.cancel(); timeoutTask = nil
    feedRoute.withLock { $0 = (nil, nil) }
    let begin = beginWaiter; beginWaiter = nil
    if let begin {
      switch result {
      case .success: begin.resume(throwing: ApplicationFailure.emptyResult)
      case .failure(let error): begin.resume(throwing: error)
      }
    }
    let finish = finishWaiter; finishWaiter = nil
    completedResult = result
    completedSessionID = sessionID
    if let finish { finish.resume(with: result) }
    sessionID = nil
    if case .failure(let error) = result, !(error is CancellationError) { onFailure?(error) }
  }
  private static func intentObject(_ intent: KeyboardVoiceIntent) -> [String: Any] {
    var object: [String: Any] = ["kind": intent.kind.rawValue]
    if let target = intent.targetLanguage { object["targetLanguage"] = target }
    if let style = intent.stylePackID { object["stylePackID"] = style }
    return object
  }
}

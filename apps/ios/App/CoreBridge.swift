import Foundation
/// Translates common Rust `CoreHost` English error messages into concise Chinese UI copy
/// so raw backend strings never leak into user-facing toasts or banners.
nonisolated func localizedCoreErrorMessage(_ raw: String) -> String {
  let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
  guard !trimmed.isEmpty else { return "核心请求未成功" }
  let lower = trimmed.lowercased()

  if lower.contains("translation requires a configured llm or omni provider") {
    return "请先在开发者模式中配置润色或全模态模型"
  }
  if lower.contains("history entry not found") {
    return "未找到该条记录"
  }
  if lower.contains("vocabulary entry not found") {
    return "未找到该词条"
  }
  if lower.contains("duplicate_vocabulary") || lower.contains("phrase already exists") {
    return "词典中已存在相同词条"
  }
  if lower.contains("audio recording is not available") {
    return "该记录没有可用的录音文件"
  }
  if lower.contains("staged audio must contain non-empty") {
    return "未检测到有效语音，请重试"
  }
  if lower.contains("timed out") || lower.contains("timeout") {
    return "请求超时，请稍后重试"
  }
  if lower.contains("offline")
    || lower.contains("dns error")
    || lower.contains("error sending request")
    || lower.contains("connection refused")
    || lower.contains("connection reset")
    || lower.contains("failed to lookup address")
    || lower.contains("network is unreachable")
  {
    return "网络连接失败，请检查网络后重试"
  }
  if lower.contains("sync restore is active") {
    return "正在恢复云端数据，请稍后重试"
  }
  if lower.contains("unauthorized") || lower.contains("invalid api key") {
    return "认证失败，请检查账号或 API Key 配置"
  }
  return trimmed
}

nonisolated struct CoreBridgeError: Error, LocalizedError, Equatable, Sendable {
  let code: String
  let message: String

  var errorDescription: String? {
    let raw = message.isEmpty ? code : message
    return localizedCoreErrorMessage(raw)
  }
}

/// Async event emitted by `CoreHost` (`{"kind":"event","event":"...","payload":...}`).
nonisolated struct CoreHostEvent: Sendable {
  let name: String
  let payloadData: Data

  func decodePayload<T: Decodable>(_ type: T.Type) throws -> T {
    try JSONDecoder().decode(type, from: payloadData)
  }
}

/// Thread-safe registry mapping opaque `uint64_t` context handles to live `CoreBridge` callbacks
/// without ever passing unretained Swift object pointers across C FFI boundaries.
private nonisolated final class CoreCallbackRegistry: @unchecked Sendable {
  static let shared = CoreCallbackRegistry()

  typealias EventSink = @Sendable (Data) -> Void
  typealias PCMSink = @Sendable (String, Data) -> Void

  private let lock = NSLock()
  private var nextContextID: UInt64 = 1
  private var eventSinks: [UInt64: EventSink] = [:]
  private var pcmSinks: [UInt64: PCMSink] = [:]

  func register(eventSink: @escaping EventSink, pcmSink: PCMSink?) -> UInt64 {
    lock.lock()
    defer { lock.unlock() }
    let id = nextContextID
    nextContextID &+= 1
    if nextContextID == 0 { nextContextID = 1 }
    eventSinks[id] = eventSink
    if let pcmSink {
      pcmSinks[id] = pcmSink
    }
    return id
  }

  func setPCMSink(_ sink: PCMSink?, for contextID: UInt64) {
    lock.lock()
    defer { lock.unlock() }
    pcmSinks[contextID] = sink
  }

  func unregister(_ contextID: UInt64) {
    lock.lock()
    defer { lock.unlock() }
    eventSinks.removeValue(forKey: contextID)
    pcmSinks.removeValue(forKey: contextID)
  }

  func dispatchEvent(contextID: UInt64, data: Data) {
    lock.lock()
    let sink = eventSinks[contextID]
    lock.unlock()
    sink?(data)
  }

  func dispatchPCM(contextID: UInt64, session: String, data: Data) {
    lock.lock()
    let sink = pcmSinks[contextID]
    lock.unlock()
    sink?(session, data)
  }
}

private nonisolated let coreEventTrampoline: OLCoreEvent = { context, bytes, length in
  guard let bytes, length > 0, length <= 8 * 1024 * 1024 else { return }
  let data = Data(bytes: bytes, count: length)
  CoreCallbackRegistry.shared.dispatchEvent(contextID: context, data: data)
}

private nonisolated let corePCMTrampoline: OLCorePCM = { context, sessionPtr, pcm, length in
  guard let sessionPtr, let pcm, length > 0, length <= 4 * 1024 * 1024 else { return }
  let session = String(cString: sessionPtr)
  let data = Data(bytes: pcm, count: length)
  CoreCallbackRegistry.shared.dispatchPCM(contextID: context, session: session, data: data)
}

/// CoreHost creation and destruction perform blocking I/O. Serialize both away from the
/// main actor, including the diagnostic read paired with each call to ol_ios_create.
private nonisolated enum CoreHostLifecycle {
  private static let queue = DispatchQueue(label: "app.openless.ios.corehost.lifecycle", qos: .userInitiated)

  static func create(config: Data, context: UInt64) -> Task<UInt64, Error> {
    Task.detached(priority: .userInitiated) {
      try await withCheckedThrowingContinuation { continuation in
        queue.async {
          let handle = config.withUnsafeBytes { buffer -> UInt64 in
            guard let base = buffer.bindMemory(to: UInt8.self).baseAddress else { return 0 }
            return ol_ios_create(base, config.count, coreEventTrampoline, corePCMTrampoline, context)
          }
          if handle != 0 {
            continuation.resume(returning: handle)
          } else {
            let diagnostic = readLastCreateError()
            if !diagnostic.isEmpty {
              NSLog("[CoreBridge] ol_ios_create failed: %@", diagnostic)
            }
            continuation.resume(throwing: CoreBridgeError(
              code: "init_failed",
              message: diagnostic.isEmpty ? "共享业务核心初始化失败" : "共享业务核心初始化失败（\(diagnostic)）"
            ))
          }
        }
      }
    }
  }

  static func destroy(after creation: Task<UInt64, Error>?) {
    guard let creation else { return }
    Task.detached(priority: .utility) {
      guard let handle = try? await creation.value else { return }
      queue.async { ol_ios_destroy(handle) }
    }
  }

  private static func readLastCreateError() -> String {
    var buffer = [UInt8](repeating: 0, count: 1024)
    let count = buffer.withUnsafeMutableBytes { raw -> Int in
      guard let base = raw.bindMemory(to: UInt8.self).baseAddress else { return 0 }
      return Int(ol_ios_last_error(base, raw.count))
    }
    return String(decoding: buffer.prefix(min(count, buffer.count)), as: UTF8.self)
  }
}

/// Swift 6 strict-concurrency bridge wrapping the `platforms/ios-host/include/OpenLessCore.h` C ABI.
@MainActor
final class CoreBridge: Sendable {
  typealias NativePCMSink = @Sendable (String, Data) -> Void

  let contractVersion: UInt32
  var onEvent: (@MainActor (CoreHostEvent) -> Void)?

  private let configuration: Data
  private var hostHandle: UInt64 = 0
  private var creation: Task<UInt64, Error>?
  private var wireTask: Task<Void, Never>?
  private var wireInput: AsyncStream<Data>.Continuation?
  private var contextID: UInt64 = 0
  private var pendingResponses: [String: CheckedContinuation<Data, Error>] = [:]
  private var closed = false
  private nonisolated let feederTracker = CorePCMFeederTracker()

  init(
    dataDirectory: URL,
    cacheDirectory: URL? = nil,
    appGroupDirectory: URL? = nil,
    developerMode: Bool = false,
    pcmSink: NativePCMSink? = nil
  ) throws {
    self.contractVersion = ol_ios_contract_version()

    let resolvedCacheDir = cacheDirectory
      ?? FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first?
        .appendingPathComponent("OpenLessCoreCache", isDirectory: true)
      ?? FileManager.default.temporaryDirectory.appendingPathComponent("OpenLessCoreCache", isDirectory: true)

    let appVersion = (Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String) ?? "1.0.0"
    var bootstrap: [String: Any] = [
      "dataDir": dataDirectory.path,
      "cacheDir": resolvedCacheDir.path,
      "locale": Locale.preferredLanguages.first ?? "zh-Hans",
      "appVersion": appVersion,
      "developerMode": developerMode,
      "mobileProductWhitelist": true,
    ]
    if let appGroupDirectory {
      bootstrap["appGroupDir"] = appGroupDirectory.path
    }
    configuration = try JSONSerialization.data(withJSONObject: bootstrap)

    let (stream, input) = AsyncStream<Data>.makeStream()
    wireInput = input
    contextID = CoreCallbackRegistry.shared.register(
      eventSink: { rawData in input.yield(rawData) },
      pcmSink: pcmSink
    )
    _ = startCreationIfNeeded()
    wireTask = Task { @MainActor [weak self] in
      for await message in stream {
        self?.handleWireMessage(message)
      }
    }
  }

  private func startCreationIfNeeded() -> Task<UInt64, Error> {
    if let creation { return creation }
    let attempt = CoreHostLifecycle.create(config: configuration, context: contextID)
    let task = Task { @MainActor [weak self] in
      do {
        return try await attempt.value
      } catch {
        // An unavailable Keychain or protected directory may recover after unlock.
        // Keep concurrent callers on this attempt, then allow the next request to retry.
        self?.creation = nil
        throw error
      }
    }
    creation = task
    return task
  }

  deinit {
    feederTracker.invalidateAll()
    if contextID != 0 {
      CoreCallbackRegistry.shared.unregister(contextID)
    }
    wireInput?.finish()
    wireTask?.cancel()
    CoreHostLifecycle.destroy(after: creation)
  }

  func setPCMSink(_ sink: NativePCMSink?) {
    guard contextID != 0 else { return }
    CoreCallbackRegistry.shared.setPCMSink(sink, for: contextID)
  }

  func close() {
    guard !closed else { return }
    closed = true
    feederTracker.invalidateAll()
    let waiters = pendingResponses
    pendingResponses.removeAll()
    for (_, continuation) in waiters {
      continuation.resume(throwing: CancellationError())
    }
    if contextID != 0 {
      CoreCallbackRegistry.shared.unregister(contextID)
      contextID = 0
    }
    wireInput?.finish()
    wireInput = nil
    wireTask?.cancel()
    wireTask = nil
    hostHandle = 0
    CoreHostLifecycle.destroy(after: creation)
    creation = nil
  }

  /// Sends a JSON command (`{"id":"<uuid>","action":"<name>","payload":{...}}`) and awaits the correlated response value JSON.
  /// Always nests command arguments under `"payload"` so business fields named `"id"` (style pack ID, vocabulary group ID,
  /// history ID, etc.) are never overwritten by the wire envelope request correlation ID.
  func control(_ payload: [String: Any]) async throws -> Data {
    guard let action = payload["action"] as? String, !action.isEmpty else {
      throw CoreBridgeError(code: "invalid_argument", message: "核心请求缺少 action")
    }
    var args = payload
    args.removeValue(forKey: "action")
    return try await send(action: action, payload: args)
  }

  func send(action: String, payload: [String: Any] = [:]) async throws -> Data {
    try Task.checkCancellation()
    guard !closed else {
      throw CoreBridgeError(code: "core_closed", message: "共享核心尚未就绪，请稍后重试。")
    }
    if hostHandle == 0 {
      let handle = try await startCreationIfNeeded().value
      try Task.checkCancellation()
      guard !closed else { throw CancellationError() }
      hostHandle = handle
    }

    let requestID = UUID().uuidString.lowercased()
    let envelope: [String: Any] = [
      "id": requestID,
      "action": action,
      "payload": payload,
    ]
    let requestData = try JSONSerialization.data(withJSONObject: envelope)

    return try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation { continuation in
        guard !Task.isCancelled, !closed else {
          continuation.resume(throwing: CancellationError())
          return
        }
        pendingResponses[requestID] = continuation
        let status: Int32 = requestData.withUnsafeBytes { rawBuffer in
          guard let base = rawBuffer.bindMemory(to: UInt8.self).baseAddress else { return -1 }
          return ol_ios_command(hostHandle, base, requestData.count)
        }
        if status != 0 {
          if let removed = pendingResponses.removeValue(forKey: requestID) {
            removed.resume(throwing: CoreBridgeError(code: "command_rejected", message: "核心请求未成功"))
          }
        }
      }
    } onCancel: {
      Task { @MainActor [weak self] in
        if let removed = self?.pendingResponses.removeValue(forKey: requestID) {
          removed.resume(throwing: CancellationError())
        }
      }
    }
  }

  /// Replies to a Rust-initiated host request (`nativeCaptureStart`, `nativeTranscribeFinish`, etc.).
  func reply(requestID: String, ok: Bool, value: [String: Any]? = nil, error: String? = nil) {
    guard !closed, hostHandle != 0 else { return }
    var body: [String: Any] = [
      "requestId": requestID,
      "ok": ok,
    ]
    if let value { body["value"] = value }
    if let error { body["error"] = error }
    guard let data = try? JSONSerialization.data(withJSONObject: body) else { return }
    data.withUnsafeBytes { rawBuffer in
      guard let base = rawBuffer.bindMemory(to: UInt8.self).baseAddress else { return }
      _ = ol_ios_reply(hostHandle, base, data.count)
    }
  }

  /// Feeds raw 16kHz Int16 Mono PCM chunks into an active CoreHost session.
  /// Safe to call off MainActor using a captured `PCMFeeder`.
  func makePCMFeeder() -> CorePCMFeeder? {
    guard !closed, hostHandle != 0 else { return nil }
    let feeder = CorePCMFeeder(hostHandle: hostHandle)
    feederTracker.register(feeder)
    return feeder
  }

  func feedPCM(session: String, data: Data) {
    guard !closed, hostHandle != 0, !data.isEmpty else { return }
    session.withCString { cSession in
      data.withUnsafeBytes { rawBuffer in
        guard let base = rawBuffer.bindMemory(to: UInt8.self).baseAddress else { return }
        _ = ol_ios_feed_pcm(hostHandle, cSession, base, data.count)
      }
    }
  }

  // MARK: - Wire Demultiplexing

  private func handleWireMessage(_ rawData: Data) {
    guard !closed else { return }
    // Single-pass JSON parse (eliminates the previous JSONDecoder + JSONSerialization double-parse).
    guard let object = try? JSONSerialization.jsonObject(with: rawData) as? [String: Any],
          let kind = object["kind"] as? String
    else {
      return
    }

    switch kind {
    case "response":
      guard let id = object["id"] as? String,
            let continuation = pendingResponses.removeValue(forKey: id)
      else {
        return
      }
      if (object["ok"] as? Bool) == true {
        let valueData = Self.serializeSubPayload(object["value"])
        continuation.resume(returning: valueData)
      } else {
        let code = (object["code"] as? String) ?? "core_error"
        let rawMessage = (object["error"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let message = localizedCoreErrorMessage(rawMessage.isEmpty ? code : rawMessage)
        continuation.resume(throwing: CoreBridgeError(code: code, message: message))
      }

    case "event":
      guard let eventName = object["event"] as? String else { return }
      let payloadData = Self.serializeSubPayload(object["payload"])
      onEvent?(CoreHostEvent(name: eventName, payloadData: payloadData))

    default:
      break
    }
  }

  private static func serializeSubPayload(_ value: Any?) -> Data {
    guard let value, !(value is NSNull) else {
      return Data("{}".utf8)
    }
    if JSONSerialization.isValidJSONObject(value),
       let serialized = try? JSONSerialization.data(withJSONObject: value)
    {
      return serialized
    }
    if let primitive = try? JSONSerialization.data(withJSONObject: ["value": value]) {
      return primitive
    }
    return Data("{}".utf8)
  }
}

private nonisolated final class CorePCMFeederTracker: @unchecked Sendable {
  private struct WeakBox {
    weak var value: CorePCMFeeder?
  }

  private let lock = NSLock()
  private var feeders: [WeakBox] = []

  func register(_ feeder: CorePCMFeeder) {
    lock.lock()
    feeders.removeAll { $0.value == nil }
    feeders.append(WeakBox(value: feeder))
    lock.unlock()
  }

  func invalidateAll() {
    lock.lock()
    let snapshot = feeders.compactMap(\.value)
    feeders.removeAll()
    lock.unlock()
    for feeder in snapshot {
      feeder.invalidate()
    }
  }
}

/// Lock-free `Sendable` handle wrapper for feeding audio-thread PCM buffers to `CoreHost`
/// without hopping to `MainActor`.
nonisolated final class CorePCMFeeder: @unchecked Sendable {
  private let lock = NSLock()
  private var hostHandle: UInt64

  init(hostHandle: UInt64) {
    self.hostHandle = hostHandle
  }

  func invalidate() {
    lock.lock()
    hostHandle = 0
    lock.unlock()
  }

  func feed(session: String, pcm: Data) {
    guard !pcm.isEmpty else { return }
    lock.lock()
    defer { lock.unlock() }
    let handle = hostHandle
    guard handle != 0 else { return }
    session.withCString { cSession in
      pcm.withUnsafeBytes { rawBuffer in
        guard let base = rawBuffer.bindMemory(to: UInt8.self).baseAddress else { return }
        _ = ol_ios_feed_pcm(handle, cSession, base, pcm.count)
      }
    }
  }
}

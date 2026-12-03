import Foundation
import Security

private nonisolated enum KeychainAccessibilityUpgrader {
  private static let services = [
    "app.openless.ios.corehost.credentials.v1",
    "app.openless.ios.corehost.account.v1",
  ]

  /// Upgrades existing CoreHost Keychain items to `AfterFirstUnlockThisDeviceOnly`
  /// so background voice wakeups and app relaunches never lose Keychain readability.
  static func upgradeIfNeeded() {
    for service in services {
      let query: [CFString: Any] = [
        kSecClass: kSecClassGenericPassword,
        kSecAttrService: service,
      ]
      let update: [CFString: Any] = [
        kSecAttrAccessible: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
      ]
      _ = SecItemUpdate(query as CFDictionary, update as CFDictionary)
    }
  }
}
import OpenLessShared

private nonisolated let delivery = NativeDelivery()
private nonisolated struct CallbackKind: Decodable { let kind: String }
private nonisolated let audioSinks = NativeAudioSinks()

/// The C callback must not access MainActor's receivers table for local PCM.
private nonisolated final class NativeAudioSinks: @unchecked Sendable {
  typealias Sink = @Sendable (String, Data) -> NativeAudioDisposition
  private let lock = NSLock()
  private var sinks: [UInt64: Sink] = [:]

  func set(_ sink: Sink?, token: UInt64) {
    lock.lock()
    defer { lock.unlock() }
    sinks[token] = sink
  }
  func get(token: UInt64) -> Sink? {
    lock.lock()
    defer { lock.unlock() }
    return sinks[token]
  }
}

struct NativePayload: Decodable { var text: String?; var provider: String? }
struct CoreResult: Decodable {
  let rawText: String
  let polishedText: String
  let durationMs: UInt64
  let inserted: String
}
struct CoreGeneratedPreview: Decodable {
  let sessionID: String
  let text: String
  let providerType: String
  let model: String?
  let promptKind: String
}
struct CoreEvent: Decodable {
  let kind: String
  let event: String?
  let reason: String?
  let requestID: String?
  let operation: String?
  let sessionID: String?
  let clientSessionID: String?
  let payload: NativePayload?
  let result: CoreResult?
  let entries: [CoreHistoryEntry]?
  let level: Float?
  let elapsedMs: UInt64?
  let message: String?
  let ok: Bool?
  let json: String?
  let text: String?
  let stage: String?
  let intent: KeyboardVoiceIntent?
  let outputDisposition: String?
  let preview: CoreGeneratedPreview?
}

private struct SyncHostNotificationPayload: Decodable {
  let event: String
  let reason: String?
}

private nonisolated let eventCallback: OLCoreEvent = { token, bytes, length in
  guard let bytes, length > 0, length <= 2 * 1024 * 1024 else { return }
  let data = Data(bytes: bytes, count: length)
  if (try? JSONDecoder().decode(CallbackKind.self, from: data).kind) == "level" {
    guard delivery.offerLevel(token: token, data: data) else { return }
    DispatchQueue.main.async {
      guard let latest = delivery.takeLevel(token: token) else { return }
      MainActor.assumeIsolated { CoreBridge.receivers[token]?.receive(latest) }
    }
  } else {
    DispatchQueue.main.async {
      MainActor.assumeIsolated { CoreBridge.receivers[token]?.receive(data) }
    }
  }
}
private nonisolated let pcmCallback: OLCorePCM = { token, session, bytes, length in
  guard let bytes, let session, length > 0, length <= 64 * 1024 else { return }
  let id = String(cString: session)
  let data = Data(bytes: bytes, count: length)
  if let sink = audioSinks.get(token: token) {
    switch sink(id, data) {
    case .consumed: return
    case .overflow:
      DispatchQueue.main.async {
        MainActor.assumeIsolated {
          CoreBridge.receivers[token]?.onAudioFailure?(id, "录音超过本地识别容量，已停止本次录音。")
        }
      }
      return
    case .forwardToMain: break
    }
  }
  switch delivery.reservePCM(token: token, session: id) {
  case .discard: return
  case .overflow:
    DispatchQueue.main.async {
      MainActor.assumeIsolated {
        CoreBridge.receivers[token]?.onAudioFailure?(id, "界面处理音频不及时，已停止本次录音，请重试。")
      }
    }
    return
  case .accept: break
  }
  // Only the explicitly selected MainActor Apple backend needs this bounded hop.
  DispatchQueue.main.async {
    defer { delivery.releasePCM(token: token, session: id) }
    MainActor.assumeIsolated { CoreBridge.receivers[token]?.onAudio?(id, data) }
  }
}

final class CoreBridge {
  fileprivate static var receivers: [UInt64: CoreBridge] = [:]
  private static var nextToken: UInt64 = 1
  nonisolated let handle: UInt64
  private let token: UInt64
  private var controls: [String: CheckedContinuation<Data, any Error>] = [:]
  private var controlWatchdog: Task<Void, Never>?
  private var concurrentWatchdogs: [String: Task<Void, Never>] = [:]
  private var queuedControls: [(id: String, command: [String: Any])] = []
  private var activeControlID: String?
  private var activeControlCommand: [String: Any]?
  private var activeControlBusyRetries = 0
  private var activeControlTimedOut = false
  private var closed = false
  private var mutationRequests: Set<String> = []
  /// True only while an exclusive local configuration mutation is running or queued;
  /// read-only queries and background account/marketplace network checks never block voice.
  var hasPendingControls: Bool { !mutationRequests.isEmpty }
  var onConfigurationMutation: (() -> Void)?
  var onEvent: ((CoreEvent) -> Void)?
  var onAudio: ((String, Data) -> Void)?
  var onAudioFailure: ((String, String) -> Void)?

  func setAudioSink(_ sink: (@Sendable (String, Data) -> NativeAudioDisposition)?) {
    audioSinks.set(sink, token: token)
  }

  private init(handle: UInt64, token: UInt64) {
    self.handle = handle
    self.token = token
  }
  static func open(directory: URL, developerMode: Bool) async throws -> CoreBridge {
    let token = nextToken
    nextToken += 1
    let config = try JSONSerialization.data(withJSONObject: ["dataDir": directory.path, "developerMode": developerMode])
    let handle = await Task.detached {
      config.withUnsafeBytes { bytes in
        ol_ios_create(
          bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, eventCallback, pcmCallback,
          token)
      }
    }.value
    guard handle != 0 else {
      throw NSError(
        domain: "OpenLessCore", code: 1, userInfo: [NSLocalizedDescriptionKey: "共享业务核心初始化失败"])
    }
    let bridge = CoreBridge(handle: handle, token: token)
    receivers[token] = bridge
    Task.detached(priority: .utility) {
      KeychainAccessibilityUpgrader.upgradeIfNeeded()
    }
    return bridge
  }
  fileprivate func receive(_ data: Data) {
    if let syncEvent = try? JSONDecoder().decode(SyncHostNotificationPayload.self, from: data) {
      if syncEvent.event == "syncStateChanged" {
        NotificationCenter.default.post(name: Notification.Name("app.openless.ios.coreSyncStateChanged"), object: nil)
        return
      }
      if syncEvent.event == "syncRestoreCommitted" {
        NotificationCenter.default.post(name: Notification.Name("app.openless.ios.coreSyncRestoreCommitted"), object: nil)
        return
      }
    }
    guard let event = try? JSONDecoder().decode(CoreEvent.self, from: data) else { return }
    if event.kind == "syncStateChanged" {
      NotificationCenter.default.post(name: Notification.Name("app.openless.ios.coreSyncStateChanged"), object: nil)
      return
    }
    if event.kind == "syncRestoreCommitted" {
      NotificationCenter.default.post(name: Notification.Name("app.openless.ios.coreSyncRestoreCommitted"), object: nil)
      return
    }
    if event.kind == "controlResult", let id = event.requestID {
      if event.ok == true, let data = event.json?.data(using: .utf8) {
        finishHostSlotAndComplete(id, result: .success(data))
      } else {
        let message = event.message ?? "核心请求未成功"
        if activeControlID == id,
          message == "another control request is active",
          activeControlBusyRetries < 3,
          let retryCommand = activeControlCommand
        {
          let nextAttempt = activeControlBusyRetries + 1
          controlWatchdog?.cancel()
          controlWatchdog = nil
          activeControlID = nil
          activeControlCommand = nil
          activeControlTimedOut = false
          queuedControls.insert((id, retryCommand), at: 0)
          controlWatchdog = Task { [weak self] in
            do { try await Task.sleep(for: .milliseconds(180)) } catch { return }
            guard let self, !self.closed else { return }
            self.activeControlBusyRetries = nextAttempt
            self.sendNextControl(preservingRetryCount: true)
          }
          return
        }
        finishHostSlotAndComplete(id, result: .failure(DeveloperError.rejected(message)))
      }
      return
    }
    onEvent?(event)
  }

  /// Releases the serialized Host slot upon authoritative Rust reply (or watchdog recovery)
  /// and resolves the caller continuation if it was not already detached by cancellation/timeout.
  private func finishHostSlotAndComplete(_ id: String, result: Result<Data, any Error>) {
    concurrentWatchdogs.removeValue(forKey: id)?.cancel()
    let continuation = controls.removeValue(forKey: id)
    if mutationRequests.remove(id) != nil {
      onConfigurationMutation?()
    }
    if activeControlID == id {
      controlWatchdog?.cancel()
      controlWatchdog = nil
      activeControlID = nil
      activeControlCommand = nil
      activeControlBusyRetries = 0
      activeControlTimedOut = false
      sendNextControl()
    }
    continuation?.resume(with: result)
  }

  private func completeQueuedControl(_ id: String, result: Result<Data, any Error>) {
    concurrentWatchdogs.removeValue(forKey: id)?.cancel()
    let continuation = controls.removeValue(forKey: id)
    if mutationRequests.remove(id) != nil { onConfigurationMutation?() }
    continuation?.resume(with: result)
  }

  private func handleHostWatchdogTimeout(_ id: String) {
    guard activeControlID == id else { return }
    // Resume the waiting caller on timeout, but track that the Host slot timed out so a late reply is still drained cleanly.
    if let continuation = controls.removeValue(forKey: id) {
      if mutationRequests.remove(id) != nil { onConfigurationMutation?() }
      continuation.resume(throwing: DeveloperError.timedOut)
    }
    if !activeControlTimedOut {
      // Allow one bounded grace window (15s) for Rust to deliver its late response before forcing slot reset.
      activeControlTimedOut = true
      controlWatchdog = Task { [weak self] in
        do { try await Task.sleep(for: .seconds(15)) } catch { return }
        self?.forceReleaseStalledSlot(id)
      }
    } else {
      forceReleaseStalledSlot(id)
    }
  }

  private func forceReleaseStalledSlot(_ id: String) {
    guard activeControlID == id else { return }
    controlWatchdog?.cancel()
    controlWatchdog = nil
    activeControlID = nil
    activeControlCommand = nil
    activeControlBusyRetries = 0
    activeControlTimedOut = false
    if mutationRequests.remove(id) != nil { onConfigurationMutation?() }
    sendNextControl()
  }

  private func sendNextControl(preservingRetryCount: Bool = false) {
    guard !closed, activeControlID == nil, !queuedControls.isEmpty else { return }
    let next = queuedControls.removeFirst()
    activeControlID = next.id
    activeControlCommand = next.command
    if !preservingRetryCount { activeControlBusyRetries = 0 }
    activeControlTimedOut = false
    controlWatchdog?.cancel()
    controlWatchdog = Task { [weak self] in
      do { try await Task.sleep(for: .seconds(75)) } catch { return }
      self?.handleHostWatchdogTimeout(next.id)
    }
    if !command(next.command) {
      finishHostSlotAndComplete(next.id, result: .failure(DeveloperError.unavailable))
    }
  }

  private static func isExclusiveMutation(_ action: [String: Any]) -> Bool {
    let reads: Set<String> = [
      "audioSettings", "snapshot", "library", "searchHistory", "historyDetail",
      "audioAsset", "vocabulary", "styleLibrary", "styleDetail", "capabilitySnapshot",
      "translationConfiguration", "marketplaceList", "marketplaceDetail", "listModels",
      "validate", "rewrite",
    ]
    guard let name = action["action"] as? String else { return true }
    if reads.contains(name) { return false }
    let nested = (action["request"] as? [String: Any])?["command"] as? String
    if name == "vocabularyBridge" && ["snapshot", "proposals"].contains(nested ?? "") {
      return false
    }
    if name == "accountSync" {
      return nested == "applyRestore"
    }
    return true
  }

  private func cancelControl(_ id: String) {
    concurrentWatchdogs.removeValue(forKey: id)?.cancel()
    if activeControlID != id {
      queuedControls.removeAll { $0.id == id }
      completeQueuedControl(id, result: .failure(CancellationError()))
    } else {
      // Detach caller immediately on cancellation, while keeping the Host watchdog active
      // so a hung or dropped Rust reply can never wedge subsequent queued controls (P1-1).
      _ = mutationRequests.remove(id)
      let continuation = controls.removeValue(forKey: id)
      continuation?.resume(throwing: CancellationError())
    }
  }
  func control(_ action: [String: Any]) async throws -> Data {
    try Task.checkCancellation()
    guard !closed, controls.count < 48 else { throw DeveloperError.unavailable }
    let id = UUID().uuidString
    let exclusive = Self.isExclusiveMutation(action)
    return try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation { continuation in
        if Task.isCancelled {
          continuation.resume(throwing: CancellationError())
          return
        }
        controls[id] = continuation
        if exclusive { mutationRequests.insert(id) }
        var command = action
        command["operation"] = "control"
        command["requestID"] = id
        if exclusive {
          queuedControls.append((id, command))
          sendNextControl()
        } else {
          concurrentWatchdogs[id] = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(45)) } catch { return }
            self?.completeQueuedControl(id, result: .failure(DeveloperError.timedOut))
          }
          if !self.command(command) {
            completeQueuedControl(id, result: .failure(DeveloperError.unavailable))
          }
        }
      }
    } onCancel: {
      Task { @MainActor [weak self] in
        self?.cancelControl(id)
      }
    }
  }
  @discardableResult func command(_ object: [String: Any]) -> Bool {
    guard let data = try? JSONSerialization.data(withJSONObject: object) else { return false }
    return data.withUnsafeBytes { bytes in
      ol_ios_command(handle, bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count) == 0
    }
  }
  func reply(_ request: String, value: [String: Any] = [:], error: String? = nil) {
    var object: [String: Any] = ["requestID": request, "ok": error == nil, "value": value]
    if let error { object["error"] = error }
    guard let data = try? JSONSerialization.data(withJSONObject: object) else { return }
    _ = data.withUnsafeBytes { bytes in
      ol_ios_reply(handle, bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count)
    }
  }
  nonisolated func feed(_ data: Data, session: String) -> Int32 {
    session.withCString { id in
      data.withUnsafeBytes { bytes in
        ol_ios_feed_pcm(handle, id, bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count)
      }
    }
  }
  func close() async {
    closed = true
    audioSinks.set(nil, token: token)
    controlWatchdog?.cancel()
    controlWatchdog = nil
    for task in concurrentWatchdogs.values { task.cancel() }
    concurrentWatchdogs.removeAll()
    activeControlID = nil
    activeControlCommand = nil
    activeControlBusyRetries = 0
    activeControlTimedOut = false
    queuedControls.removeAll()
    for id in Array(controls.keys) { completeQueuedControl(id, result: .failure(CancellationError())) }
    Self.receivers[token] = nil
    let handle = handle
    await Task.detached { ol_ios_destroy(handle) }.value
    delivery.remove(token: token)
  }
}

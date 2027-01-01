import Dispatch
import Foundation
import os

public enum AudioSessionRole: String, Sendable {
  case recording
  case historyPlayback
}

public struct AudioSessionLease: Equatable, Sendable {
  fileprivate let id = UUID()
}

public enum AudioSessionRevocationReason: Equatable, Sendable {
  case preempted
  case interrupted
  case mediaServicesReset
  case routeUnavailable
  case closed
}

public enum AudioSessionCoordinatorError: Equatable, LocalizedError, Sendable {
  case phoneCallActive
  case busyRecording
  case interrupted
  case mediaServicesReset
  case routeUnavailable
  case activationFailed
  case closed

  public var errorDescription: String? {
    switch self {
    case .phoneCallActive: return String(localized: "当前正在通话中，请挂断后再录音。")
    case .busyRecording: return String(localized: "正在录音中，请先停止录音再播放。")
    case .interrupted: return String(localized: "录音被系统音频打断。")
    case .mediaServicesReset: return String(localized: "系统音频服务已重置，请重试。")
    case .routeUnavailable: return String(localized: "音频输出设备已断开，请重新播放。")
    case .activationFailed: return String(localized: "音频会话启动失败，请重试。")
    case .closed: return String(localized: "音频会话已关闭。")
    }
  }
}

public enum AudioSessionEvent: Sendable {
  case interrupted
  case mediaServicesReset
  case oldOutputUnavailable

  fileprivate func activationError(for role: AudioSessionRole) -> AudioSessionCoordinatorError? {
    switch self {
    case .interrupted: return .interrupted
    case .mediaServicesReset: return .mediaServicesReset
    case .oldOutputUnavailable: return role == .historyPlayback ? .routeUnavailable : nil
    }
  }
}

public protocol AudioSessionDriver: Sendable {
  func isPhoneCallActive() -> Bool
  func activate(_ role: AudioSessionRole) throws
  func deactivate() throws
  func startObserving(_ receive: @escaping @Sendable (AudioSessionEvent) -> Void)
  func stopObserving()
}

public extension AudioSessionDriver {
  func startObserving(_ receive: @escaping @Sendable (AudioSessionEvent) -> Void) {}
  func stopObserving() {}
}

/// Owns one host audio session. The serial queue also runs the recorder's graph operations.
/// MainActor orders requests and waits for displaced owners to stop before changing audio roles.
@MainActor
public final class AudioSessionCoordinator {
  private struct Owner {
    let lease: AudioSessionLease
    let role: AudioSessionRole
    let stop: @MainActor (AudioSessionRevocationReason) async -> Void
  }

  public nonisolated let audioQueue = DispatchQueue(label: "app.openless.ios.audio", qos: .userInteractive)
  public var onMediaServicesReset: (() -> Void)?
  public var activeRole: AudioSessionRole? { owner?.role }

  private let driver: any AudioSessionDriver
  private let events = OSAllocatedUnfairLock<[AudioSessionEvent]>(initialState: [])
  private let wakeup: AsyncStream<Void>.Continuation
  private var observerTask: Task<Void, Never>?
  private var tail: Task<Void, Never>?
  private var owner: Owner?
  private var needsDeactivation = false
  private var isClosed = false
  private static let logger = Logger(subsystem: "app.openless.ios", category: "audio-session")

  public init(driver: any AudioSessionDriver) {
    self.driver = driver
    let (notifications, wakeup) = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingNewest(1))
    self.wakeup = wakeup
    let events = self.events
    driver.startObserving { event in
      events.withLock { $0.append(event) }
      wakeup.yield(())
    }
    observerTask = Task { [weak self] in
      for await _ in notifications {
        guard let self else { return }
        let operation = self.enqueue { _ = await self.processPendingEvents() }
        await operation.value
      }
    }
  }

  deinit {
    driver.stopObserving()
    wakeup.finish()
    observerTask?.cancel()
  }

  public func acquire(
    _ role: AudioSessionRole,
    onRevoked: @escaping @MainActor (AudioSessionRevocationReason) async -> Void
  ) async throws -> AudioSessionLease {
    let operation = enqueue { () -> Result<AudioSessionLease, Error> in
      do {
        return .success(try await self.activate(role, onRevoked: onRevoked))
      } catch {
        return .failure(error)
      }
    }
    let lease = try await withTaskCancellationHandler {
      try await operation.value.get()
    } onCancel: {
      operation.cancel()
    }
    if Task.isCancelled {
      await release(lease)
      throw CancellationError()
    }
    return lease
  }

  public func release(_ lease: AudioSessionLease) async {
    // A revocation callback may release its old lease while the operation is still running.
    guard owner?.lease == lease else { return }
    await enqueue {
      await self.processPendingEvents()
      guard self.owner?.lease == lease else { return }
      self.owner = nil
      try? await self.deactivate()
    }.value
  }

  public func close() async {
    if isClosed {
      await tail?.value
      return
    }
    isClosed = true
    driver.stopObserving()
    wakeup.finish()
    observerTask?.cancel()
    onMediaServicesReset = nil

    await enqueue {
      await self.stopOwner(.closed)
      try? await self.deactivate()
    }.value
  }

  private func activate(
    _ role: AudioSessionRole,
    onRevoked: @escaping @MainActor (AudioSessionRevocationReason) async -> Void
  ) async throws -> AudioSessionLease {
    try checkCanAcquire()
    await processPendingEvents()
    if role == .recording {
      let inCall = await onAudioQueue { [driver] in driver.isPhoneCallActive() }
      await processPendingEvents()
      try checkCanAcquire()
      if inCall { throw AudioSessionCoordinatorError.phoneCallActive }
    }
    try checkCanAcquire()
    guard owner?.role != .recording else { throw AudioSessionCoordinatorError.busyRecording }
    await stopOwner(.preempted)
    try await deactivate()
    await processPendingEvents()
    try checkCanAcquire()

    let result: Result<Void, Error> = await onAudioQueue { [driver] in
      Result { try driver.activate(role) }
    }
    let invalidation = await processPendingEvents(for: role)

    if case .success = result {
      // An interruption or reset during the OS call may have happened before setActive
      // succeeded. Explicitly roll back any successful activation before another request.
      needsDeactivation = true
      if let invalidation {
        try? await deactivate()
        throw invalidation
      }
      do {
        try checkCanAcquire()
      } catch {
        try? await deactivate()
        throw error
      }
      let lease = AudioSessionLease()
      owner = Owner(lease: lease, role: role, stop: onRevoked)
      return lease
    }
    try checkCanAcquire()
    if let invalidation { throw invalidation }
    if case .failure(let error as AudioSessionCoordinatorError) = result { throw error }
    if case .failure(let error) = result {
      Self.logger.error("Audio session activation failed: \(error.localizedDescription, privacy: .public)")
    }
    throw AudioSessionCoordinatorError.activationFailed
  }

  private func checkCanAcquire() throws {
    try Task.checkCancellation()
    guard !isClosed else { throw AudioSessionCoordinatorError.closed }
  }

  private func stopOwner(_ reason: AudioSessionRevocationReason) async {
    guard let owner else { return }
    self.owner = nil
    await owner.stop(reason)
  }

  private func deactivate() async throws {
    guard needsDeactivation else { return }
    let result: Result<Void, Error> = await onAudioQueue { [driver] in
      Result { try driver.deactivate() }
    }
    do {
      try result.get()
      needsDeactivation = false
    } catch {
      Self.logger.error("Audio session deactivation failed: \(error.localizedDescription, privacy: .public)")
      throw AudioSessionCoordinatorError.activationFailed
    }
  }

  @discardableResult
  private func processPendingEvents(for role: AudioSessionRole? = nil) async -> AudioSessionCoordinatorError? {
    var activationError: AudioSessionCoordinatorError?
    while true {
      let pending = events.withLock { events in
        let pending = events
        events.removeAll(keepingCapacity: true)
        return pending
      }
      guard !pending.isEmpty else { return activationError }
      for event in pending {
        if let role, let error = event.activationError(for: role) { activationError = error }
        switch event {
        case .interrupted:
          needsDeactivation = false
          await stopOwner(.interrupted)
        case .mediaServicesReset:
          needsDeactivation = false
          await stopOwner(.mediaServicesReset)
          onMediaServicesReset?()
        case .oldOutputUnavailable:
          if owner?.role == .historyPlayback {
            await stopOwner(.routeUnavailable)
            try? await deactivate()
          }
        }
      }
    }
  }

  private func enqueue<T: Sendable>(
    _ work: @escaping @MainActor () async -> T
  ) -> Task<T, Never> {
    let previous = tail
    let operation = Task {
      await previous?.value
      return await work()
    }
    tail = Task { _ = await operation.value }
    return operation
  }

  private nonisolated func onAudioQueue<T: Sendable>(_ work: @escaping @Sendable () -> T) async -> T {
    await withCheckedContinuation { continuation in
      audioQueue.async { continuation.resume(returning: work()) }
    }
  }
}

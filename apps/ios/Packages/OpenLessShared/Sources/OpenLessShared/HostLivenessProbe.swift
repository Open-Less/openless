import Darwin
import Dispatch
import Foundation

/// Atomic heartbeat metadata persisted to `host-heartbeat.json` in the App Group.
/// Written strictly on host lifecycle transitions (zero idle polling timer, zero persistent
/// file locks that could trigger `0xDEAD10CC` during background suspension).
public struct HostHeartbeat: Codable, Equatable, Sendable {
  public let pid: Int32
  public let isAlive: Bool
  public let foreground: Bool
  public let pipActive: Bool
  public let captureReady: Bool
  public let activeSessionID: UUID?
  public let updatedAt: Date

  public init(
    pid: Int32 = ProcessInfo.processInfo.processIdentifier,
    isAlive: Bool = true,
    foreground: Bool = false,
    pipActive: Bool = false,
    captureReady: Bool = false,
    activeSessionID: UUID? = nil,
    updatedAt: Date = Date()
  ) {
    self.pid = pid
    self.isAlive = isAlive
    self.foreground = foreground
    self.pipActive = pipActive
    self.captureReady = captureReady
    self.activeSessionID = activeSessionID
    self.updatedAt = updatedAt
  }
}

public enum HostLivenessState: Equatable, Sendable {
  case alive(HostHeartbeat)
  case inactive(HostHeartbeat?)
  case stale(HostHeartbeat)
  case dead(HostHeartbeat)

  public var isReadyForInstantCapture: Bool {
    if case .alive(let heartbeat) = self {
      return heartbeat.captureReady
    }
    return false
  }

  public var shouldProbeResponsiveness: Bool {
    switch self {
    case .alive, .stale: true
    case .inactive(let heartbeat): heartbeat?.isAlive == true
    case .dead: false
    }
  }

  public var mayCapture: Bool {
    switch self {
    case .alive(let heartbeat), .stale(let heartbeat): heartbeat.captureReady
    case .inactive, .dead: false
    }
  }
}

/// Sub-20ms host liveness probe combining an atomic App Group heartbeat file,
/// POSIX PID existence probing (`kill(pid, 0)` -> `0` or `EPERM` means alive, `ESRCH` means gone),
/// and an optional bounded Darwin ping-pong handshake.
public final class HostLivenessProbe: Sendable {
  public static let defaultFilename = "host-heartbeat.json"
  /// Default maximum age when the host is running foreground/PiP without an idle timer.
  public static let defaultMaxAge: TimeInterval = 3600

  public let heartbeatURL: URL
  public let appGroupIdentifier: String?
  private let sharedMemory: SharedMemoryVoiceChannel?
  private let pidChecker: @Sendable (Int32) -> Bool

  public init(
    heartbeatURL: URL,
    appGroupIdentifier: String? = nil,
    sharedMemory: SharedMemoryVoiceChannel? = nil,
    pidChecker: @escaping @Sendable (Int32) -> Bool = HostLivenessProbe.systemProcessExists
  ) {
    self.heartbeatURL = heartbeatURL
    self.appGroupIdentifier = appGroupIdentifier
    self.sharedMemory = sharedMemory
    self.pidChecker = pidChecker
  }

  public convenience init(
    location: AppGroupResolver.Location,
    sharedMemory: SharedMemoryVoiceChannel? = nil,
    pidChecker: @escaping @Sendable (Int32) -> Bool = HostLivenessProbe.systemProcessExists
  ) {
    self.init(
      heartbeatURL: location.hostHeartbeatURL,
      appGroupIdentifier: location.identifier,
      sharedMemory: sharedMemory ?? SharedMemoryVoiceChannel(url: location.voiceSharedMemoryURL),
      pidChecker: pidChecker
    )
  }

  /// Checks POSIX PID existence without requiring cross-sandbox signal privileges.
  /// - Returns `true` when `kill(pid, 0)` succeeds (`0`) or fails with `EPERM` (exists in another sandbox).
  /// - Returns `false` when `ESRCH` (process terminated / JetSammed) or invalid PID.
  public static func systemProcessExists(_ pid: Int32) -> Bool {
    guard pid > 0 else { return false }
    if kill(pid, 0) == 0 { return true }
    return errno == EPERM
  }

  // MARK: - Host Writer API

  public func writeHeartbeat(_ heartbeat: HostHeartbeat) throws {
    if let sharedMemory {
      sharedMemory.writeHeartbeat(heartbeat)
      return
    }
    let directory = heartbeatURL.deletingLastPathComponent()
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    let data = try JSONEncoder().encode(heartbeat)
    try data.write(to: heartbeatURL, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
  }

  public func markInactive(
    pid: Int32 = ProcessInfo.processInfo.processIdentifier,
    now: Date = Date()
  ) throws {
    try writeHeartbeat(
      HostHeartbeat(
        pid: pid,
        isAlive: false,
        foreground: false,
        pipActive: false,
        captureReady: false,
        activeSessionID: nil,
        updatedAt: now
      )
    )
  }

  public func clear() {
    if let sharedMemory {
      sharedMemory.writeHeartbeat(
        HostHeartbeat(
          pid: ProcessInfo.processInfo.processIdentifier,
          isAlive: false,
          foreground: false,
          pipActive: false,
          captureReady: false,
          activeSessionID: nil
        )
      )
    }
    try? FileManager.default.removeItem(at: heartbeatURL)
  }

  // MARK: - Keyboard Reader & Fast Probe (< 20ms)

  public func readHeartbeat() -> HostHeartbeat? {
    if let sharedMemory, let shm = sharedMemory.readHeartbeat() {
      return shm
    }
    guard let data = try? Data(contentsOf: heartbeatURL), data.count <= 4096 else { return nil }
    return try? JSONDecoder().decode(HostHeartbeat.self, from: data)
  }

  /// Synchronous sub-millisecond liveness check suitable for immediate Keyboard routing.
  public func checkLiveness(
    now: Date = Date(),
    maxAge: TimeInterval = HostLivenessProbe.defaultMaxAge
  ) -> HostLivenessState {
    guard let heartbeat = readHeartbeat() else {
      return .inactive(nil)
    }
    guard heartbeat.isAlive else {
      return .inactive(heartbeat)
    }
    guard pidChecker(heartbeat.pid) else {
      return .dead(heartbeat)
    }
    let age = now.timeIntervalSince(heartbeat.updatedAt)
    guard age >= -5.0 && age <= maxAge else {
      return .stale(heartbeat)
    }
    guard heartbeat.foreground || heartbeat.pipActive || heartbeat.captureReady else {
      return .inactive(heartbeat)
    }
    return .alive(heartbeat)
  }

  /// Active ping-pong verification bounded to `timeout` (default 20ms).
  /// First runs the <1ms file+PID fast check; only sends a Darwin ping if the heartbeat looks
  /// potentially alive and the caller wants proof the host run loop is actively awake (not suspended).
  public func probeResponsiveness(
    timeout: TimeInterval = 0.020,
    center: DarwinNotificationCenter = .shared,
    now: Date = Date(),
    maxAge: TimeInterval = HostLivenessProbe.defaultMaxAge
  ) async -> HostLivenessState {
    let budget = max(0.005, min(timeout, 0.250))
    let deadline = DispatchTime.now() + .nanoseconds(Int(budget * 1_000_000_000))
    let quick = checkLiveness(now: now, maxAge: maxAge)
    guard quick.shouldProbeResponsiveness, let groupID = appGroupIdentifier else { return quick }
    let heartbeat: HostHeartbeat
    switch quick {
    case .alive(let candidate), .stale(let candidate), .inactive(.some(let candidate)):
      heartbeat = candidate
    default:
      return quick
    }
    guard !Task.isCancelled else { return .stale(heartbeat) }
    let arbiter = PingPongArbiter()
    let token = center.observe(.hostPong, appGroupIdentifier: groupID, queue: .global(qos: .userInteractive)) {
      arbiter.recordResponse()
    }
    defer { token.cancel() }

    let responded = await withTaskCancellationHandler {
      await withCheckedContinuation { (continuation: CheckedContinuation<Bool, Never>) in
        // Include heartbeat I/O and observer registration in the same monotonic budget.
        let timer = DispatchSource.makeTimerSource(flags: .strict, queue: .global(qos: .userInteractive))
        timer.setEventHandler { arbiter.settle(responded: false) }
        timer.schedule(deadline: deadline, leeway: .nanoseconds(0))
        timer.activate()
        guard arbiter.install(
          continuation: continuation,
          timeout: timer,
          deadlineNanos: deadline.uptimeNanoseconds
        ) else { return }
        guard DispatchTime.now() < deadline else {
          arbiter.settle(responded: false)
          return
        }
        center.post(.hostPing, appGroupIdentifier: groupID)
      }
    } onCancel: {
      arbiter.settle(responded: false)
    }

    if responded {
      let latest = readHeartbeat() ?? heartbeat
      if latest.isAlive {
        return .alive(latest)
      }
      return .inactive(latest)
    }
    return .stale(heartbeat)
  }

  /// Registers the Host App's zero-overhead responder for `.hostPing` -> `.hostPong`.
  public func registerHostPingResponder(
    center: DarwinNotificationCenter = .shared,
    isAwake: @escaping @Sendable () -> Bool
  ) -> DarwinNotificationToken? {
    guard let groupID = appGroupIdentifier else { return nil }
    return center.observe(.hostPing, appGroupIdentifier: groupID, queue: .global(qos: .userInteractive)) {
      if isAwake() {
        center.post(.hostPong, appGroupIdentifier: groupID)
      }
    }
  }
}

/// Settles a single ping-pong handshake exactly once.
/// The first response within the deadline, the timeout, or task cancellation wins regardless of
/// which Swift task/queue happens to be scheduled first afterwards.
private final class PingPongArbiter: @unchecked Sendable {
  private let lock = NSLock()
  private var continuation: CheckedContinuation<Bool, Never>?
  private var timeout: DispatchSourceTimer?
  private var deadlineNanos: UInt64?
  private var result: Bool?

  /// Installs the waiter and deadline before posting the ping. Returns `false` (after resuming
  /// it immediately) when the handshake was already settled, e.g. by cancellation before suspension.
  func install(
    continuation: CheckedContinuation<Bool, Never>,
    timeout: DispatchSourceTimer,
    deadlineNanos: UInt64
  ) -> Bool {
    lock.lock()
    if let result {
      lock.unlock()
      timeout.cancel()
      continuation.resume(returning: result)
      return false
    }
    self.continuation = continuation
    self.timeout = timeout
    self.deadlineNanos = deadlineNanos
    lock.unlock()
    return true
  }

  func recordResponse() {
    let received = DispatchTime.now().uptimeNanoseconds
    lock.lock()
    guard result == nil, let deadlineNanos else {
      lock.unlock()
      return
    }
    settleLocked(responded: received <= deadlineNanos)
  }

  func settle(responded: Bool) {
    lock.lock()
    settleLocked(responded: responded)
  }

  private func settleLocked(responded: Bool) {
    guard result == nil else {
      lock.unlock()
      return
    }
    result = responded
    let continuation = self.continuation
    self.continuation = nil
    let timeout = self.timeout
    self.timeout = nil
    deadlineNanos = nil
    lock.unlock()
    timeout?.cancel()
    continuation?.resume(returning: responded)
  }
}

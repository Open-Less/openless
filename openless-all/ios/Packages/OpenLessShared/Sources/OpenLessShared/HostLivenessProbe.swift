import Darwin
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
    case .alive: true
    // An idle PiP host writes on transitions, so its heartbeat can age out while it is still running.
    case .stale(let heartbeat): heartbeat.foreground || heartbeat.pipActive || heartbeat.captureReady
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
    let quick = checkLiveness(now: now, maxAge: maxAge)
    guard quick.shouldProbeResponsiveness, let groupID = appGroupIdentifier else { return quick }
    let heartbeat: HostHeartbeat
    switch quick {
    case .alive(let candidate), .stale(let candidate):
      heartbeat = candidate
    default:
      return quick
    }
    let clampedTimeout = max(0.005, min(timeout, 0.250))
    let responded = await withTaskGroup(of: Bool.self) { group in
      let stream = AsyncStream<Bool> { continuation in
        let token = center.observe(.hostPong, appGroupIdentifier: groupID, queue: .global(qos: .userInteractive)) {
          continuation.yield(true)
          continuation.finish()
        }
        continuation.onTermination = { _ in
          token.cancel()
        }
        center.post(.hostPing, appGroupIdentifier: groupID)
      }

      group.addTask {
        for await ok in stream { return ok }
        return false
      }
      group.addTask {
        try? await Task.sleep(nanoseconds: UInt64(clampedTimeout * 1_000_000_000))
        return false
      }
      let first = await group.next() ?? false
      group.cancelAll()
      return first
    }

    if responded {
      let latest = readHeartbeat() ?? heartbeat
      if latest.isAlive && (latest.foreground || latest.pipActive || latest.captureReady) {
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

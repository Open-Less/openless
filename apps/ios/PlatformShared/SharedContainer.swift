import Foundation
import OpenLessShared
import OSLog

/// Unified App Group container, shared WAL Mailbox, HostLivenessProbe, and Darwin IPC facade.
/// Compiled into both `OpenLess` and `OpenLessKeyboard` (strictly extension-safe).
nonisolated enum SharedContainer {
  private static let logger = Logger(subsystem: "app.openless.ios", category: "shared-container")
  private static let stateCache = SharedContainerCache()

  static var location: AppGroupResolver.Location? {
    stateCache.resolveLocation {
      let resolved = AppGroupResolver.resolveCurrent()
      if let resolved {
        logger.notice("\(Bundle.main.bundleIdentifier ?? "unknown", privacy: .public) resolved App Group: \(resolved.identifier, privacy: .public)")
      } else {
        logger.error("App Group container unavailable for \(Bundle.main.bundleIdentifier ?? "unknown", privacy: .public)")
      }
      return resolved
    }
  }

  static var identifier: String {
    location?.identifier
      ?? (Bundle.main.object(forInfoDictionaryKey: AppGroupResolver.infoPlistKey) as? String)
      ?? AppGroupResolver.defaultIdentifier
  }

  static var containerURL: URL? {
    location?.directory
  }

  static func configuredCandidates(bundle: Bundle = .main) -> [String] {
    let configured = (bundle.object(forInfoDictionaryKey: AppGroupResolver.infoPlistKey) as? String)
      ?? AppGroupResolver.defaultIdentifier
    let extensionDict = bundle.object(forInfoDictionaryKey: "NSExtension") as? [String: Any]
    let extensionPoint = extensionDict?["NSExtensionPointIdentifier"] as? String
    return AppGroupResolver.candidates(
      configured: configured,
      bundleIdentifier: bundle.bundleIdentifier,
      extensionPoint: extensionPoint
    )
  }

  /// Read-only App Group reachability and keyboard-extension Full Access report lookup.
  /// Never fabricates or writes `KeyboardExtensionStatus`.
  static func probeAppGroupAndKeyboardReport() -> (
    appGroup: AppGroupReachability,
    keyboardReport: KeyboardExtensionStatus?
  ) {
    guard let loc = location else {
      return (.containerMissing(candidates: configuredCandidates()), nil)
    }
    var isDirectory: ObjCBool = false
    guard FileManager.default.fileExists(atPath: loc.directory.path, isDirectory: &isDirectory),
          isDirectory.boolValue
    else {
      return (.storageUnavailable(identifier: loc.identifier, reason: "container_missing"), nil)
    }
    do {
      let report = try Mailbox.readKeyboardExtensionStatus(at: loc.mailboxURL)
      return (.reachable(identifier: loc.identifier), report)
    } catch {
      return (
        .storageUnavailable(identifier: loc.identifier, reason: error.localizedDescription),
        nil
      )
    }
  }

  static var voiceSharedMemory: SharedMemoryVoiceChannel? {
    stateCache.voiceSharedMemory {
      guard let loc = location else { return nil }
      return SharedMemoryVoiceChannel(url: loc.voiceSharedMemoryURL)
    }
  }

  static var hostLivenessProbe: HostLivenessProbe? {
    stateCache.hostLivenessProbe {
      guard let loc = location else { return nil }
      return HostLivenessProbe(location: loc, sharedMemory: voiceSharedMemory)
    }
  }

  /// Returns the lazily cached App Group SQLite WAL `Mailbox` singleton.
  static func sharedMailbox() throws -> Mailbox {
    try stateCache.sharedMailbox {
      do {
        return try openMailbox()
      } catch {
        let failure = error as NSError
        logger.error("Mailbox open failed: \(identifier, privacy: .public) \(failure.domain, privacy: .public) code=\(failure.code)")
        throw error
      }
    }
  }

  /// Opens a dedicated `Mailbox` handle pointing to `<appGroup>/ipc/mailbox.sqlite3`.
  static func openMailbox() throws -> Mailbox {
    guard let loc = location else { throw ContractError.unavailable }
    let ipcDir = loc.ipcDirectoryURL
    try FileManager.default.createDirectory(at: ipcDir, withIntermediateDirectories: true)
    let protection: [FileAttributeKey: Any] = [
      .protectionKey: FileProtectionType.completeUntilFirstUserAuthentication,
    ]
    try? FileManager.default.setAttributes(protection, ofItemAtPath: ipcDir.path)

    let dbURL = loc.mailboxURL
    applyProtection(protection, toSQLiteAt: dbURL)
    let mailbox = try Mailbox(url: dbURL)
    applyProtection(protection, toSQLiteAt: dbURL)
    return mailbox
  }

  /// Opens a dedicated excluded-from-backup clipboard history mailbox.
  static func openKeyboardClipboard() throws -> Mailbox {
    guard let loc = location else { throw ContractError.unavailable }
    var directory = loc.clipboardDirectoryURL
    try FileManager.default.createDirectory(
      at: directory,
      withIntermediateDirectories: true,
      attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication]
    )
    var values = URLResourceValues()
    values.isExcludedFromBackup = true
    try? directory.setResourceValues(values)
    return try Mailbox(url: loc.clipboardMailboxURL)
  }

  static func closeSharedMailbox(checkpoint: Bool = true) {
    stateCache.closeSharedMailbox(checkpoint: checkpoint)
  }

  // MARK: - Staged Audio Helpers

  static func makeStagedAudioWriter(sessionID: UUID) throws -> StreamingStagedAudioWriter {
    guard let dir = containerURL else { throw ContractError.unavailable }
    return try StreamingStagedAudio.makeWriter(in: dir, sessionID: sessionID)
  }

  static func stagedAudioURL(filename: String) -> URL? {
    guard let dir = containerURL else { return nil }
    return StreamingStagedAudio.fileURL(in: dir, filename: filename)
  }

  @discardableResult
  static func cleanupExpiredStagedAudio(olderThan maxAge: TimeInterval = StreamingStagedAudio.retention) -> Int {
    guard let dir = containerURL else { return 0 }
    return StreamingStagedAudio.cleanupExpired(in: dir, olderThan: maxAge)
  }

  // MARK: - Cross-Process Darwin Notifications

  static func post(_ channel: DarwinNotificationChannel) {
    DarwinNotificationCenter.shared.post(channel, appGroupIdentifier: identifier)
  }

  static func observe(
    _ channel: DarwinNotificationChannel,
    handler: @escaping @MainActor @Sendable () -> Void
  ) -> DarwinNotificationToken {
    DarwinNotificationCenter.shared.observe(channel, appGroupIdentifier: identifier, queue: .main) {
      MainActor.assumeIsolated {
        handler()
      }
    }
  }

  private static func applyProtection(_ attributes: [FileAttributeKey: Any], toSQLiteAt dbURL: URL) {
    for suffix in ["", "-wal", "-shm"] {
      let path = dbURL.path + suffix
      if FileManager.default.fileExists(atPath: path) {
        try? FileManager.default.setAttributes(attributes, ofItemAtPath: path)
      }
    }
  }
}

private nonisolated final class SharedContainerCache: @unchecked Sendable {
  private let locationLock = NSLock()
  private let mailboxLock = NSLock()
  private let shmLock = NSLock()
  private var cachedLocation: AppGroupResolver.Location?
  private var cachedMailbox: Mailbox?
  private var cachedSharedMemory: SharedMemoryVoiceChannel?
  private let probeLock = NSLock()
  private var cachedLivenessProbe: HostLivenessProbe?

  func voiceSharedMemory(_ open: () -> SharedMemoryVoiceChannel?) -> SharedMemoryVoiceChannel? {
    shmLock.withLock {
      if cachedSharedMemory == nil { cachedSharedMemory = open() }
      return cachedSharedMemory
    }
  }

  func hostLivenessProbe(_ open: () -> HostLivenessProbe?) -> HostLivenessProbe? {
    probeLock.withLock {
      if cachedLivenessProbe == nil { cachedLivenessProbe = open() }
      return cachedLivenessProbe
    }
  }

  func resolveLocation(_ lookup: () -> AppGroupResolver.Location?) -> AppGroupResolver.Location? {
    locationLock.withLock {
      if cachedLocation == nil { cachedLocation = lookup() }
      return cachedLocation
    }
  }

  func sharedMailbox(_ open: () throws -> Mailbox) throws -> Mailbox {
    try mailboxLock.withLock {
      if let cachedMailbox { return cachedMailbox }
      let mailbox = try open()
      cachedMailbox = mailbox
      return mailbox
    }
  }

  func closeSharedMailbox(checkpoint: Bool) {
    mailboxLock.withLock { cachedMailbox }?.close(checkpoint: checkpoint)
  }
}

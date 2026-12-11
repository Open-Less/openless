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
        logger.info("Resolved App Group container: \(resolved.identifier, privacy: .public)")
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
      try openMailbox()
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

  /// Flushes WAL and closes the cached SQLite file handle prior to iOS background suspension
  /// so the process never triggers `0xDEAD10CC`.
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
  static func cleanupExpiredStagedAudio(olderThan maxAge: TimeInterval = 3600) -> Int {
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
  private var resolvedSharedMemory = false
  private var cachedLivenessProbe: HostLivenessProbe?

  func voiceSharedMemory(_ open: () -> SharedMemoryVoiceChannel?) -> SharedMemoryVoiceChannel? {
    shmLock.lock()
    if resolvedSharedMemory {
      let existing = cachedSharedMemory
      shmLock.unlock()
      return existing
    }
    shmLock.unlock()
    let created = open()
    shmLock.lock()
    defer { shmLock.unlock() }
    if !resolvedSharedMemory {
      cachedSharedMemory = created
      resolvedSharedMemory = true
    }
    return cachedSharedMemory
  }

  func hostLivenessProbe(_ open: () -> HostLivenessProbe?) -> HostLivenessProbe? {
    shmLock.lock()
    if let existing = cachedLivenessProbe {
      shmLock.unlock()
      return existing
    }
    shmLock.unlock()
    let created = open()
    shmLock.lock()
    defer { shmLock.unlock() }
    if let existing = cachedLivenessProbe { return existing }
    cachedLivenessProbe = created
    return created
  }

  func resolveLocation(_ lookup: () -> AppGroupResolver.Location?) -> AppGroupResolver.Location? {
    locationLock.lock()
    if let existing = cachedLocation {
      locationLock.unlock()
      return existing
    }
    locationLock.unlock()

    let resolved = lookup()

    locationLock.lock()
    defer { locationLock.unlock() }
    if let existing = cachedLocation { return existing }
    cachedLocation = resolved
    return resolved
  }

  func sharedMailbox(_ open: () throws -> Mailbox) throws -> Mailbox {
    mailboxLock.lock()
    if let existing = cachedMailbox {
      mailboxLock.unlock()
      return existing
    }
    mailboxLock.unlock()

    let opened = try open()

    mailboxLock.lock()
    if let existing = cachedMailbox {
      mailboxLock.unlock()
      opened.close(checkpoint: false)
      return existing
    }
    cachedMailbox = opened
    mailboxLock.unlock()
    return opened
  }

  func closeSharedMailbox(checkpoint: Bool) {
    mailboxLock.lock()
    let mailbox = cachedMailbox
    mailboxLock.unlock()
    // Keep the single cached `Mailbox` reference intact so callers holding it never split
    // into a second unmanaged WAL descriptor on reopen (`0xDEAD10CC` prevention).
    mailbox?.close(checkpoint: checkpoint)
  }
}

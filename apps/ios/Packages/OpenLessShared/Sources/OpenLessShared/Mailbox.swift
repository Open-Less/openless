import CSQLite
import Foundation

private extension InsertionRequest {
  static let validAge: ClosedRange<TimeInterval> = -2...300
  static let handoffWindow: TimeInterval = 60

  func canDeliver(to destination: InputTarget, age: TimeInterval, liveSessionID: UUID?, allowReturn: Bool) -> Bool {
    let withinWindow = age <= (retryIntent == nil ? Self.handoffWindow : Self.validAge.upperBound)
    return target.acceptsDelivery(
      to: destination,
      allowReturn: withinWindow && allowReturn,
      active: withinWindow && liveSessionID == sessionID
    )
  }
}

/// App Group SQLite WAL transactional mailbox shared across the Main App and Keyboard Extension.
/// Uses an internal recursive lock to serialize handle access within a process and SQLite WAL
/// `BEGIN IMMEDIATE` transactions for cross-process consistency.
///
/// Call `close(checkpoint: true)` before iOS suspends the process to release file locks cleanly
/// and avoid `0xDEAD10CC`; subsequent calls lazily reopen the database on demand.
public final class Mailbox: @unchecked Sendable {
  public let databaseURL: URL
  private let lock = NSRecursiveLock()
  private var db: OpaquePointer?
  private let transient = unsafeBitCast(-1, to: sqlite3_destructor_type.self)

  public init(url: URL) throws {
    self.databaseURL = url
    try locked {
      try openLocked()
    }
  }

  deinit {
    if let db {
      sqlite3_close_v2(db)
    }
  }

  public func close(checkpoint: Bool = true) {
    locked {
      guard let handle = db else { return }
      if checkpoint {
        // Use PASSIVE checkpoint so closing never blocks another foreground process (e.g. OpenLess.app
        // hosting OpenLessKeyboard) waiting for readers to release the WAL lock.
        _ = sqlite3_wal_checkpoint_v2(handle, nil, SQLITE_CHECKPOINT_PASSIVE, nil, nil)
      }
      sqlite3_close_v2(handle)
      db = nil
    }
  }

  // MARK: - Generic Key-Value State

  public func set<T: Encodable>(_ value: T, for key: String) throws {
    let data = try SharedContract.encode(value)
    try locked {
      let stmt = try prepare(
        "INSERT INTO state(key, value) VALUES(?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value"
      )
      defer { sqlite3_finalize(stmt) }
      bind(key, to: stmt, at: 1)
      bind(data, to: stmt, at: 2)
      try done(stmt)
    }
  }

  public func value<T: Decodable>(_ type: T.Type, for key: String) throws -> T? {
    try locked {
      let stmt = try prepare("SELECT value FROM state WHERE key = ?")
      defer { sqlite3_finalize(stmt) }
      bind(key, to: stmt, at: 1)
      let result = sqlite3_step(stmt)
      if result == SQLITE_DONE { return nil }
      guard result == SQLITE_ROW else { throw ContractError.database("read") }
      return try SharedContract.decode(type, from: blob(stmt, column: 0))
    }
  }

  public func remove(for key: String) throws {
    try locked {
      let stmt = try prepare("DELETE FROM state WHERE key = ?")
      defer { sqlite3_finalize(stmt) }
      bind(key, to: stmt, at: 1)
      try done(stmt)
    }
  }

  // MARK: - Typed Voice IPC & Shared State

  private static let commandQueueKey = "voice.command.queue.v1"
  // Old binaries can keep reading and writing the FIFO and legacy mirror unchanged.
  private static let coldLaunchCommandsKey = "voice.command.cold-launch.v1"
  private static let maxQueuedCommands = 8

  /// Appends a voice command into an atomic bounded FIFO queue (eliminating the legacy
  /// single-key overwrite race where rapid `.stopPiP` / `.cancel` clobbered an unconsumed
  /// `.startPiP` and stranded the keyboard until timeout). Also mirrors the latest command
  /// under `VoiceIPCCommand.mailboxKey` for backward compatibility.
  public func writeCommand(_ command: VoiceIPCCommand) throws {
    try transaction {
      let now = Date()
      guard !command.isExpired(now: now) else { return }
      var queue = try commandQueue()
      queue.removeAll { $0.isExpired(now: now) }

      if command.action == .cancel {
        let revoked = try removeColdLaunchCommand(forSessionID: command.sessionID, now: now)
        // If the session's start/staged-audio entry hasn't been consumed yet, revoke it locally
        // without asking the host to abort a session it never admitted.
        let hadUnconsumedEntry = revoked?.action == .startPiP
          || revoked?.action == .processStagedAudio
          || queue.contains {
            $0.sessionID == command.sessionID
              && ($0.action == .startPiP || $0.action == .processStagedAudio)
          }
        queue.removeAll { $0.sessionID == command.sessionID }
        if !hadUnconsumedEntry {
          queue.append(command)
        }
      } else {
        // Deduplicate exact same (sessionID, action) while preserving distinct actions
        // like `.startPiP` followed by `.stopPiP` in strict FIFO order.
        queue.removeAll { $0.sessionID == command.sessionID && $0.action == command.action }
        queue.append(command)
      }

      if queue.count > Self.maxQueuedCommands {
        queue = Array(queue.suffix(Self.maxQueuedCommands))
      }
      try saveCommandQueue(queue)
    }
  }

  /// Stores a single-use command for the cold-launch URL, outside the Darwin FIFO and legacy mirror.
  public func reserveColdLaunchCommand(_ command: VoiceIPCCommand) throws {
    try transaction {
      let now = Date()
      guard Self.isValidColdLaunchCommand(command, now: now) else { throw ContractError.invalidTransition }
      var reservations = try coldLaunchCommands().filter {
        !$0.isExpired(now: now) && $0.sessionID != command.sessionID
      }
      guard reservations.count < Self.maxQueuedCommands else { throw ContractError.tooLarge }
      reservations.append(command)
      try saveColdLaunchCommands(reservations)
    }
  }

  /// Atomically consumes the reservation for this URL session. Ordinary and legacy FIFO
  /// rows never authorize a cold launch, since they remain eligible for notification delivery.
  public func consumeColdLaunchCommand(sessionID: UUID) throws -> VoiceIPCCommand? {
    try transaction {
      try removeColdLaunchCommand(forSessionID: sessionID, now: Date())
    }
  }

  private static func isValidColdLaunchCommand(_ command: VoiceIPCCommand, now: Date) -> Bool {
    guard command.sessionID == command.intent.sessionID, !command.isExpired(now: now) else { return false }
    switch command.action {
    case .startPiP:
      return true
    case .processStagedAudio:
      return command.stagedAudioFilename?.isEmpty == false
    case .retryPolish:
      return command.retryInsertionID != nil
    case .stopPiP, .cancel:
      return false
    }
  }

  private func coldLaunchCommands() throws -> [VoiceIPCCommand] {
    try value([VoiceIPCCommand].self, for: Self.coldLaunchCommandsKey) ?? []
  }

  private func removeColdLaunchCommand(forSessionID sessionID: UUID, now: Date) throws -> VoiceIPCCommand? {
    let stored = try coldLaunchCommands()
    var reservations = stored.filter { Self.isValidColdLaunchCommand($0, now: now) }
    let index = reservations.firstIndex { $0.sessionID == sessionID }
    let command = index.map { reservations.remove(at: $0) }
    if reservations.count != stored.count {
      try saveColdLaunchCommands(reservations)
    }
    return command
  }

  private func saveColdLaunchCommands(_ reservations: [VoiceIPCCommand]) throws {
    if reservations.isEmpty {
      try remove(for: Self.coldLaunchCommandsKey)
    } else {
      try set(reservations, for: Self.coldLaunchCommandsKey)
    }
  }

  private func commandQueue() throws -> [VoiceIPCCommand] {
    if let queue = try value([VoiceIPCCommand].self, for: Self.commandQueueKey) {
      return queue
    }
    guard let legacy = try value(VoiceIPCCommand.self, for: VoiceIPCCommand.mailboxKey) else { return [] }
    return [legacy]
  }

  public func latestCommand() throws -> VoiceIPCCommand? {
    let queue = try commandQueue()
    let now = Date()
    return queue.last { !$0.isExpired(now: now) }
  }

  /// Atomically reads and removes the oldest queued command matching `id` (or the oldest
  /// non-expired command if `id == nil`), guaranteeing strict FIFO delivery and at-most-once execution.
  public func consumeCommand(id: UUID? = nil) throws -> VoiceIPCCommand? {
    try transaction {
      let stored = try commandQueue()
      let now = Date()
      var queue = stored.filter { !$0.isExpired(now: now) }
      let index = queue.firstIndex { id == nil || $0.id == id }
      let command = index.map { queue.remove(at: $0) }
      if queue.count != stored.count {
        try saveCommandQueue(queue)
      }
      return command
    }
  }

  public func clearCommand() throws {
    try transaction {
      try saveCommandQueue([])
      try saveColdLaunchCommands([])
    }
  }

  public func clearCommands(forSessionID sessionID: UUID) throws {
    try transaction {
      _ = try removeColdLaunchCommand(forSessionID: sessionID, now: Date())
      let queue = try commandQueue()
      let remaining = queue.filter { $0.sessionID != sessionID }
      if remaining.count != queue.count {
        try saveCommandQueue(remaining)
      }
    }
  }

  private func saveCommandQueue(_ queue: [VoiceIPCCommand]) throws {
    if let latest = queue.last {
      try set(queue, for: Self.commandQueueKey)
      try set(latest, for: VoiceIPCCommand.mailboxKey)
    } else {
      try remove(for: Self.commandQueueKey)
      try remove(for: VoiceIPCCommand.mailboxKey)
    }
  }

  public func writeHostStatus(_ status: VoiceHostStatus) throws {
    try set(status, for: VoiceHostStatus.mailboxKey)
  }

  public func hostStatus() throws -> VoiceHostStatus? {
    try value(VoiceHostStatus.self, for: VoiceHostStatus.mailboxKey)
  }

  public func writeKeyboardExtensionStatus(_ status: KeyboardExtensionStatus) throws {
    try set(status, for: KeyboardExtensionStatus.mailboxKey)
  }

  /// Probe an existing shared store without running schema setup or reviving
  /// the cached read/write handle after either process has suspended.
  public static func readKeyboardExtensionStatus(at url: URL) throws -> KeyboardExtensionStatus? {
    do {
      _ = try FileManager.default.attributesOfItem(atPath: url.path)
    } catch let error as CocoaError where error.code == .fileReadNoSuchFile || error.code == .fileNoSuchFile {
      return nil
    }
    let reader = try Mailbox(readOnly: url)
    do {
      return try reader.keyboardExtensionStatus()
    } catch is DecodingError {
      return nil
    }
  }

  private init(readOnly url: URL) throws {
    databaseURL = url
    guard sqlite3_open_v2(url.path, &db, SQLITE_OPEN_READONLY | SQLITE_OPEN_FULLMUTEX, nil) == SQLITE_OK else {
      if let db { sqlite3_close_v2(db) }
      db = nil
      throw ContractError.database("read-only open")
    }
  }

  public func keyboardExtensionStatus() throws -> KeyboardExtensionStatus? {
    try value(KeyboardExtensionStatus.self, for: KeyboardExtensionStatus.mailboxKey)
  }

  public func writeCapabilities(_ capabilities: KeyboardVoiceCapabilities) throws {
    try set(capabilities, for: KeyboardVoiceCapabilities.mailboxKey)
  }

  public func capabilities() throws -> KeyboardVoiceCapabilities? {
    try value(KeyboardVoiceCapabilities.self, for: KeyboardVoiceCapabilities.mailboxKey)
  }

  public func writePreferences(_ preferences: KeyboardPreferences) throws {
    try set(preferences, for: KeyboardPreferences.mailboxKey)
  }

  public func preferences() throws -> KeyboardPreferences {
    try value(KeyboardPreferences.self, for: KeyboardPreferences.mailboxKey) ?? KeyboardPreferences()
  }

  public func writeKeyboardSelectionOverride(_ override: KeyboardSelectionOverride) throws {
    try set(override, for: KeyboardSelectionOverride.mailboxKey)
  }

  public func keyboardSelectionOverride() throws -> KeyboardSelectionOverride? {
    try value(KeyboardSelectionOverride.self, for: KeyboardSelectionOverride.mailboxKey)
  }

  /// Removes the pending keyboard selection override ONLY if its ID matches (or unconditionally when `matchingID == nil`),
  /// so a newer override written by the keyboard while Main App was committing an older one is never lost.
  public func clearKeyboardSelectionOverride(matchingID: UUID? = nil) throws {
    try transaction {
      if let matchingID,
         let current = try value(KeyboardSelectionOverride.self, for: KeyboardSelectionOverride.mailboxKey),
         current.id != matchingID
      {
        return
      }
      try remove(for: KeyboardSelectionOverride.mailboxKey)
    }
  }

  public func writeInterfacePreferences(_ preferences: InterfacePreferences) throws {
    try set(preferences, for: InterfacePreferences.mailboxKey)
  }

  public func interfacePreferences(hasFullAccess: Bool) -> InterfacePreferences {
    guard hasFullAccess else { return InterfacePreferences() }
    let saved = try? value(InterfacePreferences.self, for: InterfacePreferences.mailboxKey)
    return InterfacePreferences.resolved(shared: saved, hasFullAccess: true)
  }

  public func writeVocabularySnapshot(_ snapshot: VocabularySnapshot) throws {
    try snapshot.validate()
    try set(snapshot, for: VocabularySnapshot.mailboxKey)
  }

  public func vocabularySnapshot() throws -> VocabularySnapshot? {
    guard let snapshot = try value(VocabularySnapshot.self, for: VocabularySnapshot.mailboxKey) else {
      return nil
    }
    try snapshot.validate()
    return snapshot
  }

  // MARK: - Cold Zero-Jump Correction Rules & Deferred History Queue

  public static let maxPendingColdVoiceRecords = 50

  public func writeCorrectionRules(_ snapshot: CorrectionRuleSnapshot) throws {
    try set(snapshot, for: CorrectionRuleSnapshot.mailboxKey)
  }

  public func correctionRules() throws -> CorrectionRuleSnapshot? {
    try value(CorrectionRuleSnapshot.self, for: CorrectionRuleSnapshot.mailboxKey)
  }

  public func appendPendingColdVoiceRecord(_ record: PendingColdVoiceRecord) throws {
    try transaction {
      var records = try value([PendingColdVoiceRecord].self, for: PendingColdVoiceRecord.mailboxKey) ?? []
      if !records.contains(where: { $0.id == record.id }) {
        records.append(record)
      }
      if records.count > Self.maxPendingColdVoiceRecords {
        records = Array(records.suffix(Self.maxPendingColdVoiceRecords))
      }
      // Keep payload safely under SharedContract.maxPayloadBytes by evicting oldest records if needed.
      while records.count > 1, (try? SharedContract.encode(records)) == nil {
        records.removeFirst()
      }
      try set(records, for: PendingColdVoiceRecord.mailboxKey)
    }
  }

  public func drainPendingColdVoiceRecords() throws -> [PendingColdVoiceRecord] {
    try transaction {
      let records = try value([PendingColdVoiceRecord].self, for: PendingColdVoiceRecord.mailboxKey) ?? []
      if !records.isEmpty {
        try remove(for: PendingColdVoiceRecord.mailboxKey)
      }
      return records
    }
  }

  // MARK: - Transactional Clipboard History

  private static let keyboardClipboardKey = "keyboard.clipboard.v2"

  public func clipboardHistory() throws -> KeyboardClipboardHistory {
    try value(KeyboardClipboardHistory.self, for: Self.keyboardClipboardKey) ?? KeyboardClipboardHistory()
  }

  @discardableResult
  public func updateClipboardHistory(
    _ change: (inout KeyboardClipboardHistory) -> Void
  ) throws -> KeyboardClipboardHistory {
    try transaction {
      var history = try clipboardHistory()
      let original = history
      change(&history)
      if history != original {
        try set(history, for: Self.keyboardClipboardKey)
      }
      return history
    }
  }

  // MARK: - Transactional Insertion Claim & ACK

  public func storeInsertion(
    _ request: InsertionRequest,
    replacing draftID: UUID? = nil,
    now: Date = Date()
  ) throws {
    guard request.text.utf8.count <= SharedContract.maxTextBytes,
          request.rawText.utf8.count <= SharedContract.maxTextBytes
    else {
      throw ContractError.tooLarge
    }
    var pending = request
    pending.state = .pending
    pending.claimedAt = nil
    pending.ackedAt = nil
    let data = try SharedContract.encode(pending)
    if let draftID {
      // Claiming or dismissing this draft invalidates a retry in flight.
      try transaction {
        guard let draft = try polishDraft(draftID, now: now), draft.target == pending.target else {
          throw ContractError.invalidTransition
        }
        try discardInsertion(draftID)
        try insertPending(pending, data: data)
      }
    } else {
      try locked { try insertPending(pending, data: data) }
    }
  }

  public func polishDraft(_ id: UUID, now: Date = Date()) throws -> InsertionRequest? {
    guard let row = try insertion(id), row.state == .pending, row.retryIntent != nil,
          InsertionRequest.validAge.contains(now.timeIntervalSince(row.createdAt)) else { return nil }
    return row
  }

  private func insertPending(_ pending: InsertionRequest, data: Data) throws {
    let stmt = try prepare(
      """
      INSERT OR IGNORE INTO insertions(id, session_id, payload, state, created, claimed_at, acked_at)
      VALUES(?, ?, ?, ?, ?, NULL, NULL)
      """
    )
    defer { sqlite3_finalize(stmt) }
    bind(pending.id.uuidString, to: stmt, at: 1)
    bind(pending.sessionID.uuidString, to: stmt, at: 2)
    bind(data, to: stmt, at: 3)
    bind(InsertionState.pending.rawValue, to: stmt, at: 4)
    sqlite3_bind_double(stmt, 5, pending.createdAt.timeIntervalSince1970)
    try done(stmt)
  }

  public func insertion(_ id: UUID) throws -> InsertionRequest? {
    try locked {
      let stmt = try prepare(
        "SELECT payload, state, claimed_at, acked_at FROM insertions WHERE id = ?"
      )
      defer { sqlite3_finalize(stmt) }
      bind(id.uuidString, to: stmt, at: 1)
      let result = sqlite3_step(stmt)
      if result == SQLITE_DONE { return nil }
      guard result == SQLITE_ROW else { throw ContractError.database("insertion") }
      return try decodeInsertionRow(stmt)
    }
  }

  /// Atomically transitions `.pending` -> `.attempting` BEFORE UIKit calls `insertText`.
  /// Rejects mismatched `InputTarget` documents or expired requests (> 300s). Non-draft insertions
  /// transition to `.targetChanged` on mismatch; unexpired recovery drafts are preserved so a
  /// wrong-app or wrong-field probe never destroys another field's draft.
  public func claimInsertion(
    _ id: UUID,
    target: InputTarget,
    sessionID: UUID? = nil,
    now: Date = Date()
  ) throws -> InsertionRequest? {
    try transaction {
      guard var item = try insertion(id), item.state == .pending else { return nil }
      let age = now.timeIntervalSince(item.createdAt)
      let validAge = InsertionRequest.validAge.contains(age)
      guard validAge, item.canDeliver(to: target, age: age, liveSessionID: sessionID, allowReturn: true) else {
        if !validAge || item.retryIntent == nil {
          try updateInsertionStateLocked(id, state: .targetChanged, claimedAt: nil, ackedAt: nil)
        }
        return nil
      }
      try updateInsertionStateLocked(id, state: .attempting, claimedAt: now, ackedAt: nil)
      item.state = .attempting
      item.claimedAt = now
      return item
    }
  }

  /// Fast read-only probe avoiding SQLite `BEGIN IMMEDIATE` write locks when the queue is empty.
  public func hasPendingInsertion() throws -> Bool {
    try locked {
      let stmt = try prepare("SELECT 1 FROM insertions WHERE state = 'pending' LIMIT 1")
      defer { sqlite3_finalize(stmt) }
      switch sqlite3_step(stmt) {
      case SQLITE_ROW: return true
      case SQLITE_DONE: return false
      default: throw ContractError.database("check pending insertions")
      }
    }
  }

  /// Result of attempting to resolve and atomically claim the newest eligible pending insertion.
  public enum PendingInsertionResolution: Equatable, Sendable {
    case claimed(InsertionRequest)
    case polishFailed(InsertionRequest)
    case targetChanged(InsertionRequest)
    case waitingForOtherHost
    case none
  }

  /// A return via another app may change the input view identifier. Keep other
  /// apps' results pending during that handoff, and claim an eligible row once.
  /// A pending session filters results across suspension. Only an uninterrupted
  /// foreground session can authorize a match based on context alone.
  public func resolveAndClaimPendingInsertion(
    for target: InputTarget,
    sessionID: UUID? = nil,
    liveSessionID: UUID? = nil,
    allowSameHostFallback: Bool = false,
    now: Date = Date()
  ) throws -> PendingInsertionResolution {
    // Fast read-only exit so keystroke checks never acquire a cross-process write transaction when empty.
    guard try hasPendingInsertion() else { return .none }
    return try transaction {
      let stmt: OpaquePointer
      if let sessionID {
        stmt = try prepare(
          "SELECT id FROM insertions WHERE state = 'pending' AND session_id = ? ORDER BY created DESC LIMIT 16"
        )
        bind(sessionID.uuidString, to: stmt, at: 1)
      } else {
        stmt = try prepare(
          "SELECT id FROM insertions WHERE state = 'pending' ORDER BY created DESC LIMIT 16"
        )
      }
      defer { sqlite3_finalize(stmt) }
      var candidateIDs: [UUID] = []
      while sqlite3_step(stmt) == SQLITE_ROW {
        if let id = UUID(uuidString: string(stmt, column: 0)) {
          candidateIDs.append(id)
        }
      }
      guard !candidateIDs.isEmpty else { return .none }

      var deferredOtherHost = false
      var latestTargetChanged: InsertionRequest?

      for id in candidateIDs {
        var item: InsertionRequest
        do {
          guard let row = try insertion(id), row.state == .pending else { continue }
          item = row
        } catch ContractError.database {
          throw ContractError.database("read pending insertion")
        } catch {
          // Quarantine an unreadable payload so later recordings can still be delivered.
          try updateInsertionStateLocked(id, state: .uncertain, claimedAt: nil, ackedAt: nil)
          continue
        }
        let age = now.timeIntervalSince(item.createdAt)
        guard InsertionRequest.validAge.contains(age) else {
          try updateInsertionStateLocked(id, state: .targetChanged, claimedAt: nil, ackedAt: nil)
          continue
        }

        let isRecoveryDraft = item.retryIntent != nil
        if item.canDeliver(
          to: target, age: age, liveSessionID: liveSessionID, allowReturn: allowSameHostFallback
        ) {
          if isRecoveryDraft { return .polishFailed(item) }
          try updateInsertionStateLocked(id, state: .attempting, claimedAt: now, ackedAt: nil)
          item.state = .attempting
          item.claimedAt = now
          return .claimed(item)
        }

        // Preserve unexpired recovery drafts (including drafts at another cursor position,
        // another host app, or undergoing retry) until explicit dismissal, claim, replacement, or 300s expiry.
        if isRecoveryDraft {
          continue
        }

        // If a fresh insertion is waiting for a specific host app (e.g. WeChat) while the keyboard
        // briefly mounts inside another host during a round-trip, keep it pending for up to 45s.
        if allowSameHostFallback,
           age <= 45,
           let itemHost = item.target.hostBundleHint, !itemHost.isEmpty,
           itemHost != target.hostBundleHint
        {
          deferredOtherHost = true
          continue
        }

        try updateInsertionStateLocked(id, state: .targetChanged, claimedAt: nil, ackedAt: nil)
        item.state = .targetChanged
        if latestTargetChanged == nil, age <= InsertionRequest.handoffWindow {
          let belongsToActiveSession = sessionID != nil && item.sessionID == sessionID
          let sameHost = !(item.target.hostBundleHint?.isEmpty ?? true)
            && item.target.hostBundleHint == target.hostBundleHint
          if belongsToActiveSession || sameHost {
            latestTargetChanged = item
          }
        }
      }

      if let changed = latestTargetChanged {
        return .targetChanged(changed)
      }
      return deferredOtherHost ? .waitingForOtherHost : .none
    }
  }

  /// Marks any still-pending insertions belonging to a cancelled session as `.targetChanged`
  /// so a cancelled recording can never deliver text into a subsequent round.
  public func revokePendingInsertions(forSessionID sessionID: UUID) throws {
    try transaction {
      let stmt = try prepare(
        "UPDATE insertions SET state = 'targetChanged' WHERE state = 'pending' AND session_id = ?"
      )
      defer { sqlite3_finalize(stmt) }
      bind(sessionID.uuidString, to: stmt, at: 1)
      try done(stmt)
    }
  }

  public func acknowledgeInsertion(_ id: UUID, now: Date = Date()) throws {
    try transaction {
      guard let current = try insertion(id), current.state == .attempting else {
        throw ContractError.invalidTransition
      }
      try updateInsertionStateLocked(
        id,
        state: .submitted,
        claimedAt: current.claimedAt ?? now,
        ackedAt: now
      )
    }
  }

  /// Revokes an insertion without erasing evidence of an in-flight write attempt.
  public func revokeInsertion(_ id: UUID) throws {
    try transaction {
      guard let item = try insertion(id) else { return }
      switch item.state {
      case .pending:
        try updateInsertionStateLocked(id, state: .targetChanged, claimedAt: nil, ackedAt: nil)
      case .attempting:
        try updateInsertionStateLocked(id, state: .uncertain, claimedAt: item.claimedAt, ackedAt: nil)
      case .submitted, .uncertain, .targetChanged:
        break
      }
    }
  }

  public func recoverUncertainInsertions() throws {
    try locked {
      try execute("UPDATE insertions SET state = 'uncertain' WHERE state = 'attempting'")
    }
  }

  public func pendingInsertions(now: Date = Date()) throws -> [InsertionRequest] {
    try locked {
      let prune = try prepare("DELETE FROM insertions WHERE created < ?")
      defer { sqlite3_finalize(prune) }
      sqlite3_bind_double(prune, 1, now.addingTimeInterval(-86_400).timeIntervalSince1970)
      try done(prune)

      let stmt = try prepare(
        "SELECT payload, state, claimed_at, acked_at FROM insertions WHERE state != 'submitted' ORDER BY created DESC LIMIT 100"
      )
      defer { sqlite3_finalize(stmt) }
      var results: [InsertionRequest] = []
      while sqlite3_step(stmt) == SQLITE_ROW {
        if let item = try? decodeInsertionRow(stmt) {
          results.append(item)
        }
      }
      return results
    }
  }

  public func clearDeliveredInsertions() throws {
    try locked {
      try execute("DELETE FROM insertions WHERE state = 'submitted'")
    }
  }

  public func discardInsertion(_ id: UUID) throws {
    try locked {
      let stmt = try prepare("DELETE FROM insertions WHERE id = ?")
      defer { sqlite3_finalize(stmt) }
      bind(id.uuidString, to: stmt, at: 1)
      try done(stmt)
    }
  }

  // MARK: - SQLite Internals

  private func openLocked() throws {
    guard db == nil else { return }
    try FileManager.default.createDirectory(
      at: databaseURL.deletingLastPathComponent(),
      withIntermediateDirectories: true
    )
    let flags = SQLITE_OPEN_CREATE | SQLITE_OPEN_READWRITE | SQLITE_OPEN_FULLMUTEX
    guard sqlite3_open_v2(databaseURL.path, &db, flags, nil) == SQLITE_OK else {
      if let db { sqlite3_close_v2(db) }
      db = nil
      throw ContractError.database("open")
    }
    do {
      try execute("PRAGMA busy_timeout=250; PRAGMA synchronous=NORMAL; PRAGMA secure_delete=ON;")
      // Check schema existence read-only first so keyboard extension opens never contend
      // on an exclusive schema/WAL DDL lock while OpenLess.app holds the same database open.
      let schemaReady = hasExistingSchemaLocked()
      if !schemaReady {
        try execute("PRAGMA journal_mode=WAL;")
        try execute(
          """
          CREATE TABLE IF NOT EXISTS state (
            key TEXT PRIMARY KEY,
            value BLOB NOT NULL
          );
          CREATE TABLE IF NOT EXISTS insertions (
            id TEXT PRIMARY KEY,
            session_id TEXT NOT NULL,
            payload BLOB NOT NULL,
            state TEXT NOT NULL,
            created REAL NOT NULL,
            claimed_at REAL,
            acked_at REAL
          );
          CREATE INDEX IF NOT EXISTS idx_insertions_state_created ON insertions(state, created DESC);
          """
        )
      }
    } catch {
      sqlite3_close_v2(db)
      db = nil
      throw error
    }
  }

  private func hasExistingSchemaLocked() -> Bool {
    guard let db else { return false }
    var stmt: OpaquePointer?
    let sql = "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name IN ('state', 'insertions')"
    guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK, let stmt else {
      return false
    }
    defer { sqlite3_finalize(stmt) }
    guard sqlite3_step(stmt) == SQLITE_ROW else { return false }
    return sqlite3_column_int(stmt, 0) >= 2
  }

  private func ensureOpenLocked() throws {
    if db == nil {
      try openLocked()
    }
  }

  private func decodeInsertionRow(_ stmt: OpaquePointer) throws -> InsertionRequest {
    var item = try SharedContract.decode(InsertionRequest.self, from: blob(stmt, column: 0))
    item.state = InsertionState(rawValue: string(stmt, column: 1)) ?? .uncertain
    if sqlite3_column_type(stmt, 2) != SQLITE_NULL {
      item.claimedAt = Date(timeIntervalSince1970: sqlite3_column_double(stmt, 2))
    } else {
      item.claimedAt = nil
    }
    if sqlite3_column_type(stmt, 3) != SQLITE_NULL {
      item.ackedAt = Date(timeIntervalSince1970: sqlite3_column_double(stmt, 3))
    } else {
      item.ackedAt = nil
    }
    return item
  }

  private func updateInsertionStateLocked(
    _ id: UUID,
    state: InsertionState,
    claimedAt: Date?,
    ackedAt: Date?
  ) throws {
    let stmt = try prepare(
      "UPDATE insertions SET state = ?, claimed_at = ?, acked_at = ? WHERE id = ?"
    )
    defer { sqlite3_finalize(stmt) }
    bind(state.rawValue, to: stmt, at: 1)
    if let claimedAt {
      sqlite3_bind_double(stmt, 2, claimedAt.timeIntervalSince1970)
    } else {
      sqlite3_bind_null(stmt, 2)
    }
    if let ackedAt {
      sqlite3_bind_double(stmt, 3, ackedAt.timeIntervalSince1970)
    } else {
      sqlite3_bind_null(stmt, 3)
    }
    bind(id.uuidString, to: stmt, at: 4)
    try done(stmt)
  }

  private func transaction<T>(_ body: () throws -> T) throws -> T {
    try locked {
      try execute("BEGIN IMMEDIATE")
      do {
        let value = try body()
        try execute("COMMIT")
        return value
      } catch {
        try? execute("ROLLBACK")
        throw error
      }
    }
  }

  private func locked<T>(_ body: () throws -> T) rethrows -> T {
    lock.lock()
    defer { lock.unlock() }
    return try body()
  }

  private func execute(_ sql: String) throws {
    try ensureOpenLocked()
    guard sqlite3_exec(db, sql, nil, nil, nil) == SQLITE_OK else {
      throw ContractError.database("execute")
    }
  }

  private func prepare(_ sql: String) throws -> OpaquePointer {
    try ensureOpenLocked()
    var stmt: OpaquePointer?
    guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK, let stmt else {
      throw ContractError.database("prepare")
    }
    return stmt
  }

  private func done(_ stmt: OpaquePointer) throws {
    guard sqlite3_step(stmt) == SQLITE_DONE else {
      throw ContractError.database("write")
    }
  }

  private func bind(_ value: String, to stmt: OpaquePointer, at index: Int32) {
    _ = value.withCString { sqlite3_bind_text(stmt, index, $0, -1, transient) }
  }

  private func bind(_ data: Data, to stmt: OpaquePointer, at index: Int32) {
    _ = data.withUnsafeBytes {
      sqlite3_bind_blob(stmt, index, $0.baseAddress, Int32($0.count), transient)
    }
  }

  private func blob(_ stmt: OpaquePointer, column: Int32) -> Data {
    guard let pointer = sqlite3_column_blob(stmt, column) else { return Data() }
    return Data(bytes: pointer, count: Int(sqlite3_column_bytes(stmt, column)))
  }

  private func string(_ stmt: OpaquePointer, column: Int32) -> String {
    guard let pointer = sqlite3_column_text(stmt, column) else { return "" }
    return String(cString: pointer)
  }
}

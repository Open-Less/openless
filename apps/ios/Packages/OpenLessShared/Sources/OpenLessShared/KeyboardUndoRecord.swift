import Foundation

/// Ephemeral in-memory record of the most recent voice insertion, enabling a safe 1-tap
/// Undo capsule in the keyboard toolbar without ever guessing at an edited document.
public struct KeyboardUndoRecord: Equatable, Sendable {
  public static let maxUndoCharacters = 2048
  public static let defaultLifetimeSeconds: TimeInterval = 30.0

  public let sessionID: UUID
  public let target: InputTarget
  public let insertedText: String
  public let characterCount: Int
  public let beforeAfterInsertionHash: String
  public let afterInsertionHash: String
  public let createdAt: Date

  public init?(
    sessionID: UUID = UUID(),
    target: InputTarget,
    insertedText: String,
    beforeContextAfterInsertion: String?,
    afterContextAfterInsertion: String?,
    replacedSelection: Bool = false,
    createdAt: Date = Date()
  ) {
    guard !replacedSelection,
          !insertedText.isEmpty,
          insertedText.count <= Self.maxUndoCharacters
    else {
      return nil
    }
    if let before = beforeContextAfterInsertion, !before.hasSuffix(insertedText.suffix(min(insertedText.count, 32))) {
      return nil
    }
    self.sessionID = sessionID
    self.target = target
    self.insertedText = insertedText
    self.characterCount = insertedText.count
    self.beforeAfterInsertionHash = InputTarget.contextHash(beforeContextAfterInsertion)
    self.afterInsertionHash = InputTarget.followingContextHash(afterContextAfterInsertion)
    self.createdAt = createdAt
  }

  public func isExpired(
    now: Date = Date(),
    maxAge: TimeInterval = KeyboardUndoRecord.defaultLifetimeSeconds
  ) -> Bool {
    now.timeIntervalSince(createdAt) > maxAge
  }

  public func matches(
    target currentTarget: InputTarget?,
    beforeContext: String?,
    afterContext: String?,
    selectedText: String?,
    now: Date = Date()
  ) -> Bool {
    guard !isExpired(now: now),
          let currentTarget,
          currentTarget.matchesDocument(target) || currentTarget == target,
          selectedText?.isEmpty != false
    else {
      return false
    }
    if !beforeAfterInsertionHash.isEmpty {
      guard InputTarget.contextHash(beforeContext) == beforeAfterInsertionHash else { return false }
    }
    if !afterInsertionHash.isEmpty {
      guard InputTarget.followingContextHash(afterContext) == afterInsertionHash else { return false }
    }
    return true
  }
}

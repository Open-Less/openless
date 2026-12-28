import Foundation
import OpenLessShared

@MainActor
final class MailboxApplicationAdapter: VoiceMailboxPort, ContentMailboxPort {
  private let mailboxProvider: () -> Mailbox?
  private let memoryProvider: () -> SharedMemoryVoiceChannel?
  private var mailbox: Mailbox? { mailboxProvider() }
  private var lastPublishedPhase: VoicePhase?
  private var lastPublishedPartial: String?

  private let notify: (DarwinNotificationChannel) -> Void

  init(
    mailboxProvider: @escaping () -> Mailbox?,
    memoryProvider: @escaping () -> SharedMemoryVoiceChannel?,
    notify: @escaping (DarwinNotificationChannel) -> Void
  ) {
    self.mailboxProvider = mailboxProvider
    self.memoryProvider = memoryProvider
    self.notify = notify
  }

  convenience init(mailbox: Mailbox?, sharedMemory: SharedMemoryVoiceChannel? = nil) {
    self.init(mailboxProvider: { mailbox }, memoryProvider: { sharedMemory }, notify: { _ in })
  }

  func currentCapabilities() throws -> KeyboardVoiceCapabilities? {
    guard let mailbox else { return nil }
    return try mailbox.capabilities()
  }

  func publishCapabilities(_ capabilities: KeyboardVoiceCapabilities) throws {
    guard let mailbox else { return }
    try mailbox.writeCapabilities(capabilities)
    notify(.capabilitiesChanged)
  }

  func publishProviderRuntime(_ runtime: ProviderRuntimeSummary) throws {
    guard let mailbox else { return }
    try mailbox.set(runtime, for: ProviderRuntimeSummary.mailboxKey)
  }

  func publishHostStatus(_ status: VoiceHostStatus) throws {
    let sharedMemory = memoryProvider()
    if let sharedMemory {
      // Write live telemetry directly to 4 KiB mmap page (~2 µs, zero SQLite WAL locks).
      sharedMemory.writeHostStatus(status)
    } else if let mailbox {
      try mailbox.writeHostStatus(status)
    }
    // Always post Darwin `.hostStatus` immediately on phase transitions or partial text changes;
    // keyboard reads level updates directly from mmap without spamming Darwin IPC at 15+ Hz.
    let phaseOrPartialChanged = (status.phase != lastPublishedPhase) || (status.partialText != lastPublishedPartial)
    lastPublishedPhase = status.phase
    lastPublishedPartial = status.partialText
    if phaseOrPartialChanged || sharedMemory == nil {
      notify(.hostStatus)
    }
  }

  func polishDraft(_ id: UUID) throws -> InsertionRequest? {
    try mailbox?.polishDraft(id)
  }

  func revokePendingInsertions(forSessionID sessionID: UUID) throws {
    try mailbox?.revokePendingInsertions(forSessionID: sessionID)
  }

  func storeInsertion(_ insertion: InsertionRequest, replacing draftID: UUID?) throws {
    guard let mailbox else { throw ContractError.unavailable }
    try mailbox.storeInsertion(insertion, replacing: draftID)
    notify(.insertionReady)
  }

  func consumeCommand(id: UUID?) throws -> VoiceIPCCommand? {
    guard let mailbox else { return nil }
    return try mailbox.consumeCommand(id: id)
  }

  func loadPreferences() throws -> KeyboardPreferences {
    guard let mailbox else { return KeyboardPreferences() }
    return try mailbox.preferences()
  }

  func savePreferences(_ preferences: KeyboardPreferences) throws {
    guard let mailbox else { return }
    try mailbox.writePreferences(preferences)
    notify(.preferencesChanged)
  }

  func currentVocabularyGeneration() throws -> UInt64 {
    try mailbox?.vocabularySnapshot()?.generation ?? 0
  }

  func publishVocabulary(_ snapshot: VocabularySnapshot) throws {
    guard let mailbox else { return }
    try mailbox.writeVocabularySnapshot(snapshot)
    notify(.vocabularyChanged)
  }

  func publishCorrectionRules(_ snapshot: CorrectionRuleSnapshot) throws {
    guard let mailbox else { return }
    try mailbox.writeCorrectionRules(snapshot)
  }

  func currentKeyboardSelectionOverride() throws -> KeyboardSelectionOverride? {
    try mailbox?.keyboardSelectionOverride()
  }

  func clearKeyboardSelectionOverride(matchingID: UUID) throws {
    try mailbox?.clearKeyboardSelectionOverride(matchingID: matchingID)
  }

  func drainPendingColdVoiceRecords() throws -> [PendingColdVoiceRecord] {
    guard let mailbox else { return [] }
    return try mailbox.drainPendingColdVoiceRecords()
  }
}

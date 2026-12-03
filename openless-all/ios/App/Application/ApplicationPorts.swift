import Foundation
import OpenLessShared

/// All control payloads stay on MainActor; only PCM crosses the audio worker boundary.
@MainActor protocol CoreControlPort: AnyObject, Sendable {
  func control(_ action: [String: Any]) async throws -> Data
}

extension CoreBridge: CoreControlPort {}

@MainActor protocol VoiceMailboxPort: AnyObject, Sendable {
  func currentCapabilities() throws -> KeyboardVoiceCapabilities?
  func publishProviderRuntime(_ value: ProviderRuntimeSummary) throws
  func publishCapabilities(_ capabilities: KeyboardVoiceCapabilities) throws
  func publishVoice(_ snapshot: VoiceHostSnapshot) throws
  func storeInsertion(_ insertion: InsertionRequest) throws
}

@MainActor protocol ContentMailboxPort: AnyObject, Sendable {
  func publishVocabulary(_ snapshot: VocabularySnapshot, proposals: VocabularyProposals) throws
}

@MainActor final class ApplicationMailboxAdapter: VoiceMailboxPort, ContentMailboxPort {
  let mailbox: Mailbox
  init(_ mailbox: Mailbox) { self.mailbox = mailbox }
  func currentCapabilities() throws -> KeyboardVoiceCapabilities? {
    try mailbox.value(KeyboardVoiceCapabilities.self, for: VoiceHostSnapshot.capabilitiesMailboxKey)
  }
  func publishProviderRuntime(_ value: ProviderRuntimeSummary) throws {
    try mailbox.set(value, for: ProviderRuntimeSummary.mailboxKey)
  }
  func publishCapabilities(_ capabilities: KeyboardVoiceCapabilities) throws {
    try mailbox.set(capabilities, for: VoiceHostSnapshot.capabilitiesMailboxKey)
    SharedContainer.post(SharedContainer.voiceStateNotification)
  }
  func publishVoice(_ snapshot: VoiceHostSnapshot) throws {
    try mailbox.set(snapshot, for: VoiceHostSnapshot.mailboxKey)
    SharedContainer.post(SharedContainer.voiceStateNotification)
  }
  func storeInsertion(_ insertion: InsertionRequest) throws { try mailbox.storeInsertion(insertion) }
  func publishVocabulary(_ snapshot: VocabularySnapshot, proposals: VocabularyProposals) throws {
    try mailbox.set(snapshot, for: VocabularySnapshot.mailboxKey)
    try mailbox.set(proposals, for: VocabularyProposals.mailboxKey)
    SharedContainer.post(SharedContainer.stateNotification)
  }
}

@MainActor protocol AudioRuntimePort: AnyObject, Sendable {
  var isAvailable: Bool { get }
  var isKeepAliveActive: Bool { get }
  func armKeepAlive()
  /// Returns only after the first converted PCM frame; throws after bounded recovery.
  func start(onPCM: @escaping @Sendable (Data) -> Void) async throws
  func stopAndDrain() async
  func cancel() async
  func display(_ phase: VoicePhase)
}

@MainActor final class HostAudioRuntimeAdapter: AudioRuntimePort {
  let audio: OnDemandAudioController
  let pip: PiPKeepAliveController
  init(audio: OnDemandAudioController, pip: PiPKeepAliveController) {
    self.audio = audio; self.pip = pip
  }
  var isAvailable: Bool { !audio.isInterrupted }
  var isKeepAliveActive: Bool { pip.isActive }
  func armKeepAlive() {
    audio.setStandbyKeepAliveArmed(true)
    pip.arm(defaultHidden: true)
    pip.startIfPossible()
  }
  func start(onPCM: @escaping @Sendable (Data) -> Void) async throws {
    try await audio.startCapture(onPCM: onPCM)
  }
  func stopAndDrain() async { await audio.stopCapture() }
  func cancel() async { await audio.cancelCapture() }
  func display(_ phase: VoicePhase) { pip.updateDisplay(phase: phase, defaultHidden: true) }
}

@MainActor protocol SpeechPreparationPort: AnyObject, Sendable {
  func invalidatePreparation() async
}

@MainActor final class NativeSpeechPreparationAdapter: SpeechPreparationPort {
  private let speech: NativeSpeechService
  init(_ speech: NativeSpeechService) { self.speech = speech }
  func invalidatePreparation() async { await speech.release() }
}

@MainActor protocol AccountIdentityCachePort: AnyObject, Sendable {
  func load() -> AccountStatus?
  func save(_ status: AccountStatus)
  func clear()
}

@MainActor final class VerifiedAccountCacheAdapter: AccountIdentityCachePort {
  private let senderID = UUID()
  func load() -> AccountStatus? { AccountProfileCache.load() }
  func save(_ status: AccountStatus) { AccountProfileCache.save(status, senderID: senderID) }
  func clear() { AccountProfileCache.clearAll() }
}

/// Core owns provider selection, recognition, polishing, translation and history writes.
/// A live implementation must feed both capture routes into that same pipeline.
@MainActor protocol VoiceProcessingPort: AnyObject, Sendable {
  var onProgress: (@MainActor @Sendable (Float, UInt64, String) -> Void)? { get set }
  var onFailure: (@MainActor @Sendable (Error) -> Void)? { get set }
  func begin(sessionID: UUID, intent: KeyboardVoiceIntent) async throws
  nonisolated func append(_ pcm: Data, sessionID: UUID) -> Bool
  func finish(sessionID: UUID) async throws -> String
  func transcript(_ text: String, sessionID: UUID, intent: KeyboardVoiceIntent) async throws -> String
  func cancel(sessionID: UUID) async
}

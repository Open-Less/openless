import Foundation
import Testing
@testable import OpenLessShared

struct HostVoiceActivationTests {
  private func target(_ revision: UInt64 = 1) -> InputTarget {
    .init(keyboardID: UUID(), documentID: UUID(), revision: revision)
  }
  @Test func legacyRequestDoesNotAuthorizeAutomaticRecording() throws {
    let request = HostVoiceActivation(target: target(), language: .chinese)
    #expect(request.phase == .requested && request.text == nil)
    #expect(!request.permitsAutomaticStart(from: request.activationURL))
    #expect(request.isValid())
    #expect(request.intent.stylePackID == "builtin.raw")
    #expect(request.activationURL.host == "activate")
    #expect(request.activationURL.query?.contains(request.id.uuidString.lowercased()) == true)
    #expect(!request.isValid(at: request.createdAt.addingTimeInterval(121)))
  }
  @Test func onlyFreshMatchingKeyboardTapStartsOnce() throws {
    let now = Date(timeIntervalSince1970: 123456)
    var request = HostVoiceActivation(target: target(), language: .english,
      startOnOpen: true, sourceApplication: "com.apple.mobilesafari", now: now)
    #expect(request.permitsAutomaticStart(from: request.activationURL, at: now))
    #expect(!request.permitsAutomaticStart(from: URL(string: "openless-ios://activate?request=" + UUID().uuidString)!, at: now))
    #expect(!request.permitsAutomaticStart(from: URL(string: "openless-ios://settings?request=" + request.id.uuidString)!, at: now))
    #expect(!request.permitsAutomaticStart(from: URL(string: request.activationURL.absoluteString + "&request=" + request.id.uuidString)!, at: now))
    #expect(!request.permitsAutomaticStart(from: request.activationURL, at: now.addingTimeInterval(121)))
    request.phase = .starting
    #expect(!request.permitsAutomaticStart(from: request.activationURL, at: now))
    request.phase = .cancelled
    #expect(!request.permitsAutomaticStart(from: request.activationURL, at: now))
  }
  @Test func legacyPersistedRequestRemainsManualAfterUpgrade() throws {
    let request = HostVoiceActivation(target: target(), language: .english)
    var json = try #require(JSONSerialization.jsonObject(with: SharedContract.encode(request)) as? [String: Any])
    json.removeValue(forKey: "startOnOpen")
    json.removeValue(forKey: "sourceApplication")
    json.removeValue(forKey: "silentHandoff")
    let old = try SharedContract.decode(HostVoiceActivation.self, from: JSONSerialization.data(withJSONObject: json))
    #expect(old.startOnOpen == nil)
    #expect(old.silentHandoff == nil && !old.isSilentHandoff)
    #expect(!old.permitsAutomaticStart(from: old.activationURL))
  }

  @Test func silentHandoffSurvivesRoundTripAndStillRequiresMatchingURL() throws {
    let request = HostVoiceActivation(target: target(), language: .english,
      startOnOpen: true, sourceApplication: "com.apple.mobilesafari", silentHandoff: true)
    let decoded = try SharedContract.decode(HostVoiceActivation.self, from: SharedContract.encode(request))
    #expect(decoded == request)
    #expect(decoded.isSilentHandoff)
    #expect(decoded.permitsAutomaticStart(from: request.activationURL))
    #expect(!decoded.permitsAutomaticStart(from: URL(string: "openless-ios://activate")!))
    let manual = HostVoiceActivation(target: target(), language: .english, silentHandoff: true)
    #expect(!manual.permitsAutomaticStart(from: manual.activationURL))
  }

  @Test func silentHandoffBindsCurrentTargetInMailboxTransaction() throws {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let mailbox = try Mailbox(url: root.appendingPathComponent("ipc.sqlite"))
    let origin = target(1)
    let other = target(2)
    var request = HostVoiceActivation(target: origin, language: .english,
      startOnOpen: true, sourceApplication: "com.apple.mobilesafari", silentHandoff: true)
    try mailbox.requestHostVoice(request)
    request.phase = .ready; request.text = "silent result"
    try mailbox.updateHostVoice(request)
    let bound = try mailbox.prepareHostVoiceInsertion(request.id, target: other)
    #expect(bound.target == other && bound.text == "silent result")
    #expect(try mailbox.claimInsertion(bound.id, target: target(3), allowAnyTarget: true)?.text == "silent result")
  }
  @Test func explicitUserRequestCanSupersedeActiveHostVoice() throws {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let mailbox = try Mailbox(url: root.appendingPathComponent("ipc.sqlite"))
    let now = Date()
    var first = HostVoiceActivation(target: target(1), language: .chinese, now: now)
    try mailbox.requestHostVoice(first, now: now)
    first.phase = .recording
    try mailbox.updateHostVoice(first)
    var snapshot = VoiceSnapshot(hostEpoch: UUID())
    snapshot.updatedAt = now
    try mailbox.set(snapshot, for: SharedContract.snapshotKey)
    let fresh = HostVoiceActivation(target: target(2), language: .english, startOnOpen: true, now: now)
    try mailbox.requestHostVoice(fresh, now: now, replacingUnresponsiveHost: true, supersedeActive: true)
    #expect(try mailbox.value(HostVoiceActivation.self, for: HostVoiceActivation.mailboxKey)?.id == fresh.id)
    #expect(throws: (any Error).self) { try mailbox.updateHostVoice(first) }
  }
  @Test func readyResultBindsCurrentTargetAndCreatesOnlyOneDurableInsertion() throws {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let mailbox = try Mailbox(url: root.appendingPathComponent("ipc.sqlite"))
    var request = HostVoiceActivation(target: target(), language: .english)
    try mailbox.requestHostVoice(request)
    let destination = target(8)
    #expect(throws: (any Error).self) { try mailbox.prepareHostVoiceInsertion(request.id, target: destination) }
    #expect(try mailbox.pendingInsertions().isEmpty)
    request.phase = .ready; request.text = "fixture return"
    try mailbox.updateHostVoice(request)
    #expect(try mailbox.pendingInsertions().isEmpty, "Publishing waits for the keyboard to attach a real current input")
    let first = try mailbox.prepareHostVoiceInsertion(request.id, target: destination)
    let duplicate = try mailbox.prepareHostVoiceInsertion(request.id, target: destination)
    #expect(first.id == duplicate.id)
    #expect(first.text == "fixture return")
    #expect(try mailbox.claimInsertion(first.id, target: destination) != nil)
    try mailbox.acknowledgeInsertion(first.id)
    #expect(try mailbox.claimInsertion(duplicate.id, target: destination) == nil)
    #expect(throws: (any Error).self) { try mailbox.prepareHostVoiceInsertion(request.id, target: self.target()) }
    #expect(throws: (any Error).self) { try mailbox.updateHostVoice(request) }
  }
  @Test func staleOrCancelledRequestsCannotDeliverOrOverwriteLiveRecording() throws {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let mailbox = try Mailbox(url: root.appendingPathComponent("ipc.sqlite"))
    var first = HostVoiceActivation(target: target(), language: .chinese)
    try mailbox.requestHostVoice(first)
    first.phase = .recording
    try mailbox.updateHostVoice(first)
    let replacement = HostVoiceActivation(target: target(), language: .english)
    #expect(throws: (any Error).self) { try mailbox.requestHostVoice(replacement) }
    first.phase = .cancelled; first.text = "must not insert"
    try mailbox.updateHostVoice(first)
    #expect(throws: (any Error).self) { try mailbox.prepareHostVoiceInsertion(first.id, target: self.target()) }
    try mailbox.requestHostVoice(replacement)
    #expect(throws: (any Error).self) { try mailbox.updateHostVoice(first) }
    #expect(try mailbox.pendingInsertions().isEmpty)
  }
  @Test func failedHandshakeCanReplaceDeadHostButNeverAFreshRecording() throws {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let mailbox = try Mailbox(url: root.appendingPathComponent("ipc.sqlite"))
    let now = Date()
    var old = HostVoiceActivation(target: target(), language: .english, now: now)
    try mailbox.requestHostVoice(old)
    old.phase = .recording
    try mailbox.updateHostVoice(old)
    var snapshot = VoiceSnapshot(hostEpoch: UUID())
    snapshot.updatedAt = now
    try mailbox.set(snapshot, for: SharedContract.snapshotKey)
    let replacement = HostVoiceActivation(target: target(), language: .english, startOnOpen: true, now: now)
    #expect(throws: (any Error).self) {
      try mailbox.requestHostVoice(replacement, now: now, replacingUnresponsiveHost: true)
    }
    snapshot.updatedAt = now.addingTimeInterval(-10)
    try mailbox.set(snapshot, for: SharedContract.snapshotKey)
    #expect(throws: (any Error).self) { try mailbox.requestHostVoice(replacement, now: now) }
    try mailbox.requestHostVoice(replacement, now: now, replacingUnresponsiveHost: true)
    #expect(try mailbox.value(HostVoiceActivation.self, for: HostVoiceActivation.mailboxKey)?.id == replacement.id)
    #expect(throws: (any Error).self) { try mailbox.updateHostVoice(old) }
  }

}

import Foundation
import OpenLessShared
import Testing
import UIKit

// KeyboardVoiceCoordinatorSource.swift links the production source into this target.
// Its runtime port allows these tests to run without an extension, WebKit, mic or Core.
@MainActor struct KeyboardVoiceCoordinatorTests {
  final class Runtime: KeyboardVoiceRuntimePort {
    var canCaptureWebAudio = true
    var onHostSnapshot: ((VoiceHostSnapshot) -> Void)?
    var onCapabilities: ((KeyboardVoiceCapabilities?) -> Void)?
    var pcm: ((Float, UInt64) -> Void)?
    var failed: ((String) -> Void)?
    var commands: [VoiceIPCCommand] = []
    var insertions: [UUID: InsertionRequest] = [:]
    var acknowledgements: [UUID] = []
    var webStarts = 0
    var webCancels = 0
    var stagedSessions: [UUID] = []
    var releasedSessions: [UUID] = []
    var hostOpenCount = 0
    func attach(controller: UIInputViewController, mailbox: Mailbox?) {}
    func updateMailbox(_ mailbox: Mailbox?) {}
    func prepare(in view: UIView) {}
    func teardown() {}
    func startWeb(in view: UIView, onPCM: @escaping (Float, UInt64) -> Void, onFailure: @escaping (String) -> Void) {
      webStarts += 1; pcm = onPCM; failed = onFailure
    }
    func stopWebAndStage(sessionID: UUID) async throws { stagedSessions.append(sessionID) }
    func cancelWeb() { webCancels += 1 }
    func send(_ command: VoiceIPCCommand) throws { commands.append(command) }
    func notifyHost() {}
    func refresh() {}
    func openHost(sessionID: UUID, intent: KeyboardVoiceIntent, processingStagedAudio: Bool,
      completion: @escaping @MainActor (Bool) -> Void) { hostOpenCount += 1; completion(true) }
    func claimInsertion(_ id: UUID, sessionID: UUID, target: InputTarget) throws -> InsertionRequest? {
      guard var value = insertions[id], value.sessionID == sessionID,
        value.target == target, value.state == .pending else { return nil }
      value.state = .attempting; insertions[id] = value
      return value
    }
    func acknowledgeInsertion(_ id: UUID) throws { acknowledgements.append(id); insertions[id]?.state = .submitted }
    func rejectInsertion(_ id: UUID) { insertions[id]?.state = .uncertain }
    func releaseStagedAudio(sessionID: UUID) { releasedSessions.append(sessionID) }
  }
  final class Fixture {
    let runtime = Runtime()
    var target = InputTarget(keyboardID: UUID(), documentID: UUID(), revision: 1)
    var inserted: [String] = []
    var notices: [String] = []
    func make() -> KeyboardVoiceCoordinator {
      KeyboardVoiceCoordinator(callbacks: .init(onPhaseChanged: { _, _, _ in }, onLevelChanged: { _ in },
        onElapsedChanged: { _ in }, onPartialTranscript: { _ in },
        onInsertText: { [weak self] text, _ in self?.inserted.append(text); return true },
        onNotice: { [weak self] message in self?.notices.append(message) }, onCapabilitiesUpdated: { _ in },
        onOpenURL: { _, completion in completion(true) }, currentTarget: { [weak self] in self?.target }), runtime: runtime)
    }
    func start(_ model: KeyboardVoiceCoordinator, intent: KeyboardVoiceIntent = KeyboardVoiceIntent()) {
      model.start(mode: .pipOnDemand, language: .chinese, intent: intent, capabilities: nil,
        target: target, hasFullAccess: true, hostView: UIView())
    }
  }

  @Test func automaticallyPrefersWebEvenWhenLegacyPreferenceIsPiP() {
    let fixture = Fixture(), model: KeyboardVoiceCoordinator
    model = fixture.make(); fixture.start(model)
    #expect(fixture.runtime.webStarts == 1)
    #expect(fixture.runtime.commands.isEmpty)
    #expect(!model.captureReady && model.phase == .starting)
    fixture.runtime.pcm?(0.3, 64)
    #expect(model.captureReady && model.phase == .recording)
    model.cancel()
  }
  @Test func webUnavailableOrZeroFrameFailureComplementsWithHostCapture() throws {
    let fixture = Fixture(), model: KeyboardVoiceCoordinator
    model = fixture.make(); fixture.start(model)
    fixture.runtime.failed?("no first PCM frame")
    #expect(model.route == .pipHost)
    #expect(fixture.runtime.commands.last?.action == .start)
    #expect(fixture.runtime.webCancels == 1)
    let id = try #require(fixture.runtime.commands.last?.sessionID)
    fixture.runtime.onHostSnapshot?(VoiceHostSnapshot(phase: .recording, sessionID: id, captureReady: true))
    #expect(model.captureReady)
    model.cancel()

    fixture.runtime.canCaptureWebAudio = false
    let hostOnly = fixture.make(); fixture.start(hostOnly)
    #expect(hostOnly.route == .pipHost)
    #expect(fixture.runtime.webStarts == 1)
    hostOnly.cancel()
  }
  @Test func stagedTranslationWaitsForFinalPolishAndDeduplicatesInsertion() async throws {
    let fixture = Fixture(), model: KeyboardVoiceCoordinator
    model = fixture.make()
    let intent = KeyboardVoiceIntent(kind: .translation, targetLanguage: "en", stylePackID: "polish")
    fixture.start(model, intent: intent)
    fixture.runtime.pcm?(0.2, 100)
    model.stop()
    for _ in 0..<20 where fixture.runtime.commands.isEmpty { await Task.yield() }
    let command = try #require(fixture.runtime.commands.first)
    #expect(command.intent == intent)
    #expect(command.rawText == nil)
    #expect(fixture.inserted.isEmpty)
    #expect(fixture.runtime.stagedSessions == [command.sessionID])
    fixture.runtime.onHostSnapshot?(VoiceHostSnapshot(phase: .processing, sessionID: command.sessionID))
    #expect(model.phase == .processing && fixture.inserted.isEmpty)
    let insertion = InsertionRequest(sessionID: command.sessionID, target: fixture.target, text: "Polished translation")
    fixture.runtime.insertions[insertion.id] = insertion
    let done = VoiceHostSnapshot(phase: .done, sessionID: command.sessionID, insertionID: insertion.id)
    fixture.runtime.onHostSnapshot?(done)
    fixture.runtime.onHostSnapshot?(done)
    #expect(fixture.inserted == ["Polished translation"])
    #expect(fixture.runtime.acknowledgements == [insertion.id])
    #expect(!model.hasActiveSession)
  }
  @Test func failedProcessingNeverInsertsRawTextAndChangedTargetFailsClosed() throws {
    let fixture = Fixture(), model: KeyboardVoiceCoordinator
    fixture.runtime.canCaptureWebAudio = false
    model = fixture.make(); fixture.start(model)
    let id = try #require(fixture.runtime.commands.first?.sessionID)
    let other = InputTarget(keyboardID: UUID(), documentID: UUID(), revision: 1)
    let insertion = InsertionRequest(sessionID: id, target: other, text: "Wrong document")
    fixture.runtime.insertions[insertion.id] = insertion
    fixture.runtime.onHostSnapshot?(VoiceHostSnapshot(phase: .done, sessionID: id, insertionID: insertion.id))
    #expect(fixture.inserted.isEmpty)
    #expect(!fixture.notices.isEmpty)
    #expect(fixture.runtime.insertions[insertion.id]?.state == .pending)
    #expect(!model.hasActiveSession)
  }
}

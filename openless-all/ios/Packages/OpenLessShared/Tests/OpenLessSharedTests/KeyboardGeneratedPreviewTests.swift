import Foundation
import Testing
@testable import OpenLessShared

struct KeyboardGeneratedPreviewTests {
  let now = Date(timeIntervalSince1970: 10_000)
  let session = UUID()
  let target = InputTarget(keyboardID: UUID(), documentID: UUID(), revision: 10)
  func start() -> KeyboardVoiceStart {
    .init(intent: .init(kind: .helpWrite), capabilities: .init(revision: UUID(), sourceLanguage: "auto",
      translationTargets: [], styles: [], canTranslate: false, canHelpWrite: true), language: .chinese)
  }
  func preview(text: String = "真正生成的预览") -> KeyboardGeneratedPreview {
    .init(sessionID: session, target: target, text: text, createdAt: now, expiresAt: now.addingTimeInterval(30))
  }
  @Test func expiredEmptyOversizeAndUnboundedPreviewReject() {
    #expect(!preview().isUsable(sessionID: session, target: target, now: now.addingTimeInterval(30)))
    #expect(!preview(text: " \n ").isUsable(sessionID: session, target: target, now: now))
    #expect(!preview(text: String(repeating: "a", count: SharedContract.maxTextBytes + 1))
      .isUsable(sessionID: session, target: target, now: now))
    let unbounded = KeyboardGeneratedPreview(sessionID: session, target: target, text: "生成内容",
      createdAt: now, expiresAt: now.addingTimeInterval(301))
    #expect(!unbounded.isUsable(sessionID: session, target: target, now: now))
  }
  @Test func durableOfferMustMatchConfirmedGeneratedTextAndTarget() {
    let preview = preview()
    let exact = InsertionRequest(sessionID: session, target: target, text: preview.text, now: now)
    #expect(preview.matches(exact, now: now))
    #expect(!preview.matches(.init(sessionID: session, target: target, text: "换成别的内容", now: now), now: now))
    #expect(!preview.matches(.init(sessionID: UUID(), target: target, text: preview.text, now: now), now: now))
    let start = start()
    #expect(KeyboardVoiceDelivery.disposition(start: start, echoedIntent: start.intent) != .insert)
    #expect(KeyboardVoiceDelivery.disposition(start: start, echoedIntent: start.intent, confirmedHelpWrite: true) == .insert)
  }
}

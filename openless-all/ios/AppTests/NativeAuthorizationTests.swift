import Speech
import Testing
@testable import OpenLess

struct NativeAuthorizationTests {
  @Test(.enabled(if: SFSpeechRecognizer.authorizationStatus() != .notDetermined))
  @MainActor func realAuthorizationCallbackReturnsToMainActorWithoutCapture() async {
    let existing = SFSpeechRecognizer.authorizationStatus()
    let received = await AppleSpeechService.speechAuthorization()
    MainActor.preconditionIsolated()
    #expect(received == existing)
  }
}

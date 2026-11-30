import Foundation
import OpenLessShared
import Testing
@testable import OpenLess

@MainActor struct VoiceCaptureBackendTests {
  @Test func diagnosticsPreferActiveRelayThenFreshKeyboardCaptureThenPiP() {
    let now = Date(timeIntervalSince1970: 100)
    var state = VoiceCaptureCircuitBreakerState(osVersionKey: "26.0-test", updatedAt: now)
    state.recordFailure(.aborted, osVersionKey: state.osVersionKey, threshold: 1, now: now)
    let keyboard = VoiceCaptureDiagnostics(activeMode: .wkWebView, updatedAt: now)
    let current = AppController.projectVoiceCaptureDiagnostics(preference: .automatic, state: state,
      keyboard: keyboard, externalAudioActive: false, pipReady: true, now: now)
    #expect(current.activeMode == .wkWebView)
    #expect(current.wkWebViewCircuitBroken)
    #expect(current.lastFallbackReason == "webkit.aborted")

    let stale = AppController.projectVoiceCaptureDiagnostics(preference: .automatic, state: state,
      keyboard: keyboard, externalAudioActive: false, pipReady: true, now: now.addingTimeInterval(5))
    #expect(stale.activeMode == .pip)
    let relay = AppController.projectVoiceCaptureDiagnostics(preference: .wkWebView, state: state,
      keyboard: nil, externalAudioActive: true, pipReady: false, now: now)
    #expect(relay.activeMode == .wkWebView)
    #expect(relay.preferredRoute == .wkWebView)

    state.reset(osVersionKey: "26.0-test", now: now)
    let reset = AppController.projectVoiceCaptureDiagnostics(preference: .pip, state: state,
      keyboard: keyboard, externalAudioActive: false, pipReady: false, now: now)
    #expect(reset.activeMode == .unavailable)
    #expect(!reset.wkWebViewCircuitBroken && reset.lastFallbackReason == nil)
  }

  @Test func involuntaryStopOnlyGrantsOneLockRecovery() {
    let controller = UUID()
    let replacement = UUID()
    var recovery = PiPLockRecovery()
    recovery.didStop(generation: controller)
    #expect(!recovery.consumeOnUnlock(generation: replacement, active: false))
    recovery.didLock(generation: controller, active: true, recovering: false)
    recovery.didStop(generation: controller)
    #expect(recovery.consumeOnUnlock(generation: replacement, active: false))
    #expect(!recovery.consumeOnUnlock(generation: replacement, active: false))
    recovery.didLock(generation: replacement, active: false, recovering: true)
    recovery.reset()
    #expect(!recovery.consumeOnUnlock(generation: replacement, active: false))
  }
}

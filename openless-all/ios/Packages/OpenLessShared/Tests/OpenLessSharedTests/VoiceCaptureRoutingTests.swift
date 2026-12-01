import Foundation
import Testing
@testable import OpenLessShared

struct VoiceCaptureRoutingTests {
  @Test func automaticRoutingHonorsIntentResourcesAndHostLiveness() {
    var context = VoiceCaptureRouteContext(preferredRoute: .automatic, osMajorVersion: 26,
      circuitBreaker: .init(), intent: .init(), localSpeechReady: true, hostLive: false,
      hostBackgroundReady: false, hostInForeground: false, hasFullAccess: true)
    #expect(VoiceCaptureRouter.decide(context) == .wkWebViewLocalSpeech)
    context.hostLive = true
    #expect(VoiceCaptureRouter.decide(context) == .wkWebViewLocalSpeech)
    context.localSpeechReady = false
    #expect(VoiceCaptureRouter.decide(context) == .wkWebViewHostRelay)
    // iOS 26+ automatic keeps the WKWebView relay even when the host's background lease is ready.
    context.hostBackgroundReady = true
    #expect(VoiceCaptureRouter.decide(context) == .wkWebViewHostRelay)
    context.hostBackgroundReady = false
    context.hostLive = false
    #expect(VoiceCaptureRouter.decide(context) == .pipSilentHandoff)
    context.localSpeechReady = true
    for intent in [KeyboardVoiceIntent(stylePackID: "style.custom"), .init(kind: .translation), .init(kind: .helpWrite)] {
      context.intent = intent
      #expect(VoiceCaptureRouter.decide(context) == .pipSilentHandoff)
      context.hostLive = true
      #expect(VoiceCaptureRouter.decide(context) == .wkWebViewHostRelay)
      context.hostLive = false
    }
    context.intent = .init()
    context.circuitBreaker.isTripped = true
    context.hostLive = true
    #expect(VoiceCaptureRouter.decide(context) == .pipSilentHandoff)
    context.hostBackgroundReady = true
    #expect(VoiceCaptureRouter.decide(context) == .pipDirect)
    context.hostLive = false
    #expect(VoiceCaptureRouter.decide(context) == .pipSilentHandoff)
  }

  @Test func olderSystemsAndForcedRoutesUseStableAdmissionRules() {
    var context = VoiceCaptureRouteContext(preferredRoute: .automatic, osMajorVersion: 16,
      circuitBreaker: .init(), intent: .init(), localSpeechReady: true, hostLive: true,
      hostBackgroundReady: false, hostInForeground: true, hasFullAccess: true)
    for version in 16...25 {
      context.osMajorVersion = version
      #expect(VoiceCaptureRouter.decide(context) == .pipDirect)
    }
    context.preferredRoute = .wkWebView
    context.circuitBreaker.isTripped = true
    context.localSpeechReady = false
    #expect(VoiceCaptureRouter.decide(context) == .wkWebViewHostRelay)
    context.hostLive = false
    #expect(VoiceCaptureRouter.decide(context) == .wkWebViewLocalSpeech)
    context.preferredRoute = .pip
    #expect(VoiceCaptureRouter.decide(context) == .pipSilentHandoff)
    context.hostLive = true
    #expect(VoiceCaptureRouter.decide(context) == .pipDirect)
    context.hasFullAccess = false
    for route in VoiceCaptureRoutePreference.allCases {
      context.preferredRoute = route
      #expect(VoiceCaptureRouter.decide(context) == .unavailable(reason: "full_access_required"))
    }
  }

  @Test func circuitBreakerTracksOnlyCaptureFailuresAndResetsByBuild() {
    let now = Date(timeIntervalSince1970: 100)
    var state = VoiceCaptureCircuitBreakerState(osVersionKey: "26.0-A", updatedAt: now)
    state.recordFailure(.firstFrameTimeout, osVersionKey: "26.0-A", now: now)
    #expect(state.consecutiveFailures == 1 && !state.isTripped)
    for failure in [VoiceCaptureFailureKind.userDeniedPermission, .recognizerUnavailable] {
      state.recordFailure(failure, osVersionKey: "26.0-A", now: now)
      #expect(state.lastFallbackReason == failure.diagnosticCode)
      #expect(state.consecutiveFailures == 1 && !state.isTripped)
    }
    state.recordFailure(.webContentTerminated, detail: "process exited", osVersionKey: "26.0-A", now: now)
    #expect(state.consecutiveFailures == 2 && state.isTripped)
    #expect(state.lastFallbackReason == "webkit.process_terminated: process exited")
    let upgrade = state.normalized(for: "26.0-B", now: now)
    #expect(upgrade == .init(osVersionKey: "26.0-B", updatedAt: now))
    state.recordSuccess(osVersionKey: "26.0-A", now: now)
    #expect(state == .init(osVersionKey: "26.0-A", updatedAt: now))
    state.recordFailure(.aborted, osVersionKey: "26.0-B", threshold: 1, now: now)
    #expect(state.osVersionKey == "26.0-B" && state.isTripped)
    state.reset(osVersionKey: "26.0-B", now: now)
    #expect(state == upgrade)
  }

  @Test func trippedBreakerReopensWebKitAfterCooldown() {
    let now = Date(timeIntervalSince1970: 100)
    let state = VoiceCaptureCircuitBreakerState(osVersionKey: "26.0-A", isTripped: true, updatedAt: now)
    #expect(state.normalized(for: "26.0-A", now: now.addingTimeInterval(599)).isTripped)
    #expect(!state.normalized(for: "26.0-A", now: now.addingTimeInterval(600)).isTripped)
  }

  @Test func browserErrorsDistinguishExplicitDenialFromWebKitPolicy() {
    let classify = VoiceCaptureErrorClassifier.classifyJSError
    #expect(classify("NotAllowedError", "Permission denied by user") == .userDeniedPermission)
    #expect(classify("NotAllowedError", "Document is sandboxed") == .notAllowedByWebKit)
    #expect(classify("NotAllowedError", "Permission denied") == .notAllowedByWebKit)
    #expect(classify("NotSupportedError", "") == .notSupported)
    #expect(classify("AbortError", "") == .aborted)
    #expect(classify("SyntaxError", "") == .bridgeLoadFailed)
  }

  @Test func diagnosticsRemainOptionalInLegacySnapshots() throws {
    var snapshot = VoiceSnapshot(hostEpoch: UUID())
    let old = try SharedContract.decode(VoiceSnapshot.self, from: SharedContract.encode(snapshot))
    #expect(old.captureDiagnostics == nil)
    snapshot.captureDiagnostics = .init(activeMode: .pip, preferredRoute: .wkWebView,
      wkWebViewCircuitBroken: true, lastFallbackReason: "webkit.not_allowed")
    #expect(try SharedContract.decode(VoiceSnapshot.self, from: SharedContract.encode(snapshot)) == snapshot)
  }

  @Test func preRoutePlanShortCircuitsKnownRoutesAndTerminalProbes() {
    let healthy = VoiceCaptureCircuitBreakerState()
    var tripped = VoiceCaptureCircuitBreakerState()
    tripped.isTripped = true

    // Cold Mode 1A: known available skips both speech and stale host wait.
    let knownLocal = VoiceCaptureRouter.preRoutePlan(
      preferredRoute: .automatic, osMajorVersion: 26, circuitBreaker: healthy,
      intent: .init(), speechState: .available, hostFresh: false,
      hostPossiblyReachable: true, hasFullAccess: true)
    #expect(!knownLocal.needsWait)

    // Cold Mode 1A: pending speech + stale host short-circuits as soon as speech becomes available.
    let coldAuto = VoiceCaptureRouter.preRoutePlan(
      preferredRoute: .automatic, osMajorVersion: 26, circuitBreaker: healthy,
      intent: .init(), speechState: .idle, hostFresh: false,
      hostPossiblyReachable: true, hasFullAccess: true)
    #expect(coldAuto.probeLocalSpeech && coldAuto.probeHost && coldAuto.canShortCircuitOnLocalSpeech)
    #expect(coldAuto.isSatisfied(speechState: .available, hostFresh: false))
    #expect(!coldAuto.isSatisfied(speechState: .probing, hostFresh: true))
    #expect(coldAuto.isSatisfied(speechState: .unavailable, hostFresh: true))

    // Live Mode 1B: known unavailable never waits on Speech again.
    let liveRelay = VoiceCaptureRouter.preRoutePlan(
      preferredRoute: .automatic, osMajorVersion: 26, circuitBreaker: healthy,
      intent: .init(), speechState: .unavailable, hostFresh: true,
      hostPossiblyReachable: true, hasFullAccess: true)
    #expect(!liveRelay.needsWait)

    // Forced PiP and tripped circuit never probe Speech.
    let forcedPiP = VoiceCaptureRouter.preRoutePlan(
      preferredRoute: .pip, osMajorVersion: 26, circuitBreaker: healthy,
      intent: .init(), speechState: .idle, hostFresh: false,
      hostPossiblyReachable: true, hasFullAccess: true)
    #expect(!forcedPiP.probeLocalSpeech && forcedPiP.probeHost)
    #expect(forcedPiP.isSatisfied(speechState: .idle, hostFresh: true))

    let circuitTripped = VoiceCaptureRouter.preRoutePlan(
      preferredRoute: .automatic, osMajorVersion: 26, circuitBreaker: tripped,
      intent: .init(), speechState: .idle, hostFresh: true,
      hostPossiblyReachable: true, hasFullAccess: true)
    #expect(!circuitTripped.needsWait)

    // Non-raw intents never probe Speech.
    let styled = VoiceCaptureRouter.preRoutePlan(
      preferredRoute: .automatic, osMajorVersion: 26, circuitBreaker: healthy,
      intent: KeyboardVoiceIntent(stylePackID: "style.custom"), speechState: .idle,
      hostFresh: true, hostPossiblyReachable: true, hasFullAccess: true)
    #expect(!styled.needsWait)

    // Forced WKWebView with unreachable host skips both probes.
    let forcedWebViewCold = VoiceCaptureRouter.preRoutePlan(
      preferredRoute: .wkWebView, osMajorVersion: 26, circuitBreaker: healthy,
      intent: .init(), speechState: .idle, hostFresh: false,
      hostPossiblyReachable: false, hasFullAccess: true)
    #expect(!forcedWebViewCold.needsWait)
  }
}

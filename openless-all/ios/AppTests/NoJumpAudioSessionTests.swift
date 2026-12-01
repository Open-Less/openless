import AVFoundation
import Foundation
import Testing
import UIKit
@testable import OpenLess

@MainActor private final class AudioDriverProbe: KeyboardAudioSessionDriver {
  enum Failure: Error { case rejected }
  var calls: [String] = []
  var failCapture = false
  var failRelease = false
  var diagnosticReport: String { calls.joined(separator: ",") }
  func preparePiP() throws { calls.append("preparePiP") }
  func configureCapture() throws {
    calls.append("capture")
    if failCapture { throw Failure.rejected }
  }
  func configurePlayback() throws { calls.append("playback") }
  func release() throws {
    calls.append("release")
    if failRelease { throw Failure.rejected }
  }
}

@MainActor private final class AudioEnvironment {
  let driver = AudioDriverProbe()
  var foreground = true
  var unlocked = true
  var permission = true
  var pip = false
  let idleTimeout: TimeInterval
  lazy var audio = NoJumpAudioSession(driver: driver,
    permission: { [unowned self] in self.permission },
    unlocked: { [unowned self] in self.unlocked },
    foreground: { [unowned self] in self.foreground },
    idleKeepAliveTimeout: idleTimeout,
    observeSystem: false)
  init(idleTimeout: TimeInterval = NoJumpAudioSession.defaultIdleKeepAliveTimeout) {
    self.idleTimeout = idleTimeout
    audio.isBackgroundCaptureAvailable = { [unowned self] in self.pip }
  }
}

/// Tests actual ownership/admission methods with a fake system driver. These
/// establish Option A state transitions, bounded idle auto-release, and release
/// ordering, not iOS background microphone rights.
@MainActor struct NoJumpAudioSessionTests {
  @Test func optionAKeepAliveRetainsWarmSessionAcrossRepeatedBackgroundCaptures() async throws {
    let e = AudioEnvironment()
    try await e.audio.activate()
    let generation = try #require(e.audio.generation)
    try e.audio.preparePiPStart()
    e.pip = true
    e.foreground = false
    e.audio.settlePiPStart(pipActive: true)
    #expect(e.audio.ownsAudioSession)
    #expect(e.audio.isHoldingIdleKeepAlive)
    #expect(e.audio.isReady)
    #expect(e.audio.admits(generation))

    for _ in 0..<2 {
      let token = try e.audio.acquireCapture(admission: .keyboard(generation))
      #expect(e.audio.ownsAudioSession)
      #expect(!e.audio.isHoldingIdleKeepAlive)
      e.audio.releaseCapture(token)
      #expect(e.audio.ownsAudioSession)
      #expect(e.audio.isHoldingIdleKeepAlive)
      #expect(e.audio.isReady)
      #expect(e.audio.generation == generation)
    }
    #expect(e.driver.calls == ["preparePiP", "capture", "capture"])

    e.audio.deactivate()
    #expect(!e.audio.ownsAudioSession)
    #expect(!e.audio.hasActivationIntent)
    #expect(!e.audio.isHoldingIdleKeepAlive)
    #expect(e.driver.calls == ["preparePiP", "capture", "capture", "release"])
  }

  @Test func boundedIdleKeepAliveAutoReleasesAfterTimeoutAndResetsOnCapture() async throws {
    let e = AudioEnvironment(idleTimeout: 0.18)
    var expiredCount = 0
    e.audio.onIdleExpired = { expiredCount += 1 }
    try await e.audio.activate()
    let generation = try #require(e.audio.generation)
    try e.audio.preparePiPStart()
    e.pip = true
    e.foreground = false
    e.audio.settlePiPStart(pipActive: true)

    try await Task.sleep(for: .milliseconds(90))
    #expect(expiredCount == 0)
    #expect(e.audio.ownsAudioSession)

    // Acquiring & releasing a capture resets the bounded idle timer.
    let token = try e.audio.acquireCapture(admission: .keyboard(generation))
    e.audio.releaseCapture(token)
    try await Task.sleep(for: .milliseconds(90))
    #expect(expiredCount == 0)
    #expect(e.audio.ownsAudioSession)

    // Allowing the bounded idle window to elapse automatically releases audio.
    try await Task.sleep(for: .milliseconds(160))
    #expect(expiredCount == 1)
    #expect(!e.audio.ownsAudioSession)
    #expect(!e.audio.hasActivationIntent)
    #expect(!e.audio.isHoldingIdleKeepAlive)
    #expect(e.driver.calls == ["preparePiP", "capture", "release"])
  }

  @Test func foregroundCaptureWithoutPiPReleasesImmediately() async throws {
    let e = AudioEnvironment()
    try await e.audio.activate()
    #expect(e.driver.calls.isEmpty)
    #expect(!e.audio.ownsAudioSession)
    let token = try e.audio.acquireCapture(admission: .foreground)
    #expect(e.audio.ownsAudioSession)
    e.audio.releaseCapture(token)
    #expect(!e.audio.ownsAudioSession)
    #expect(!e.audio.isHoldingIdleKeepAlive)
    #expect(e.driver.calls == ["capture", "release"])
  }

  @Test func failedOrCancelledPiPSettlementReleasesAudioImmediately() async throws {
    let e = AudioEnvironment()
    try await e.audio.activate()
    try e.audio.preparePiPStart()
    #expect(e.audio.ownsAudioSession)
    e.audio.settlePiPStart(pipActive: false)
    #expect(!e.audio.ownsAudioSession)
    #expect(!e.audio.isHoldingIdleKeepAlive)
    #expect(e.driver.calls == ["preparePiP", "release"])
  }

  @Test func pipStopWhileIdleReleasesWarmAudioImmediately() async throws {
    let e = AudioEnvironment()
    try await e.audio.activate()
    try e.audio.preparePiPStart()
    e.pip = true
    e.foreground = false
    e.audio.settlePiPStart(pipActive: true)
    #expect(e.audio.ownsAudioSession)
    #expect(e.audio.isHoldingIdleKeepAlive)

    e.pip = false
    e.audio.backgroundCapabilityDidChange()
    #expect(!e.audio.ownsAudioSession)
    #expect(!e.audio.isHoldingIdleKeepAlive)
    #expect(e.driver.calls == ["preparePiP", "release"])
  }

  @Test func lockUnlockAndForegroundVisitKeepIntentWithoutStartingAudioWhenIdle() async throws {
    let e = AudioEnvironment()
    try await e.audio.activate()
    let generation = try #require(e.audio.generation)
    e.pip = true; e.foreground = false
    e.audio.handle(Notification(name: UIApplication.protectedDataWillBecomeUnavailableNotification))
    #expect(e.audio.hasActivationIntent)
    #expect(!e.audio.admits(generation))
    e.audio.handle(Notification(name: UIApplication.protectedDataDidBecomeAvailableNotification))
    #expect(e.audio.admits(generation))
    e.foreground = true; e.audio.foregroundChanged()
    e.foreground = false; e.audio.foregroundChanged()
    #expect(e.audio.admits(generation))
    #expect(e.driver.calls.isEmpty)
  }

  @Test func screenLockKeepsWarmKeepAliveSession() async throws {
    let e = AudioEnvironment()
    try await e.audio.activate()
    try e.audio.preparePiPStart()
    e.pip = true; e.foreground = false
    e.audio.settlePiPStart(pipActive: true)
    #expect(e.audio.ownsAudioSession && e.audio.isHoldingIdleKeepAlive)

    // Lock only blocks new starts; the warm session must survive so video-call PiP keeps running.
    e.audio.handle(Notification(name: UIApplication.protectedDataWillBecomeUnavailableNotification))
    #expect(e.audio.ownsAudioSession)
    #expect(e.driver.calls == ["preparePiP"])
  }

  @Test func interruptionStopsCaptureAndReleasesImmediatelyWithoutReopeningMic() async throws {
    let e = AudioEnvironment()
    try await e.audio.activate()
    e.pip = true
    let generation = try #require(e.audio.generation)
    let token = try e.audio.acquireCapture(admission: .keyboard(generation))
    e.audio.onInterruption = { e.audio.releaseCapture(token) }
    e.audio.handle(Notification(name: AVAudioSession.interruptionNotification,
      userInfo: [AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.began.rawValue]))
    #expect(!e.audio.isReady)
    #expect(!e.audio.ownsAudioSession)
    #expect(!e.audio.isHoldingIdleKeepAlive)
    e.audio.handle(Notification(name: AVAudioSession.interruptionNotification,
      userInfo: [AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.ended.rawValue]))
    #expect(e.audio.generation == generation)
    #expect(e.driver.calls == ["capture", "release"])
  }

  @Test func routeChangesWhileIdleNeverReclaimAnotherAppsOutput() async throws {
    let e = AudioEnvironment()
    try await e.audio.activate()
    e.foreground = false; e.pip = true
    for reason in [AVAudioSession.RouteChangeReason.newDeviceAvailable, .oldDeviceUnavailable,
      .override, .categoryChange, .noSuitableRouteForCategory] {
      e.audio.handle(Notification(name: AVAudioSession.routeChangeNotification,
        userInfo: [AVAudioSessionRouteChangeReasonKey: reason.rawValue]))
    }
    #expect(e.audio.isReady)
    #expect(e.driver.calls.isEmpty)
  }

  @Test func pipStartupReleaseCannotDeactivateAnOngoingCapture() async throws {
    let e = AudioEnvironment()
    try await e.audio.activate()
    try e.audio.preparePiPStart()
    let token = try e.audio.acquireCapture(admission: .foreground)
    e.audio.settlePiPStart(pipActive: false)
    #expect(e.driver.calls == ["preparePiP", "capture"])
    e.audio.releaseCapture(token)
    #expect(e.driver.calls == ["preparePiP", "capture", "release"])
  }

  @Test func startupRetainsSessionAcrossCaptureReleaseThenStartsBoundedIdleWindow() async throws {
    let e = AudioEnvironment(idleTimeout: 0.12)
    try await e.audio.activate()
    let generation = try #require(e.audio.generation)
    try e.audio.preparePiPStart()
    let token = try e.audio.acquireCapture(admission: .foreground)
    e.audio.releaseCapture(token)
    #expect(e.driver.calls == ["preparePiP", "capture", "preparePiP"])
    e.pip = true
    e.foreground = false
    e.audio.settlePiPStart(pipActive: true)
    #expect(e.audio.admits(generation))
    #expect(e.audio.ownsAudioSession)
    #expect(e.audio.isHoldingIdleKeepAlive)
    try await Task.sleep(for: .milliseconds(200))
    #expect(!e.audio.hasActivationIntent)
    #expect(!e.audio.ownsAudioSession)
    #expect(e.driver.calls.last == "release")
  }

  @Test func idleInterruptionReleasesWarmAudioAndPreservesGenerationWithoutReactivating() async throws {
    let e = AudioEnvironment()
    try await e.audio.activate()
    let generation = try #require(e.audio.generation)
    try e.audio.preparePiPStart()
    e.pip = true
    e.foreground = false
    e.audio.settlePiPStart(pipActive: true)
    #expect(e.audio.ownsAudioSession)
    e.audio.handle(Notification(name: AVAudioSession.interruptionNotification,
      userInfo: [AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.began.rawValue]))
    #expect(e.audio.hasActivationIntent)
    #expect(!e.audio.admits(generation))
    #expect(!e.audio.ownsAudioSession)
    e.audio.handle(Notification(name: AVAudioSession.interruptionNotification,
      userInfo: [AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.ended.rawValue]))
    #expect(e.audio.admits(generation))
    #expect(e.driver.calls == ["preparePiP", "release"])
  }

  @Test func failedCaptureReleasesPartialConfigurationAndPreservesPiPIntent() async throws {
    let e = AudioEnvironment()
    try await e.audio.activate()
    let generation = e.audio.generation
    e.driver.failCapture = true
    #expect(throws: AudioDriverProbe.Failure.self) {
      _ = try e.audio.acquireCapture(admission: .foreground)
    }
    #expect(e.driver.calls == ["capture", "release"])
    #expect(!e.audio.ownsAudioSession)
    #expect(e.audio.generation == generation)
  }

  @Test func playbackBlocksNewCaptureThenReleasesAndKeepsActivation() async throws {
    let e = AudioEnvironment()
    try await e.audio.activate()
    let generation = e.audio.generation
    let token = try e.audio.acquirePlayback()
    #expect(e.audio.generation == nil)
    #expect(throws: VoiceFailure.self) { _ = try e.audio.acquireCapture(admission: .foreground) }
    e.audio.releasePlayback(token)
    #expect(e.audio.generation == generation)
    #expect(e.driver.calls == ["playback", "release"])
  }

  @Test func staleCaptureTokenAndOldGenerationCannotAffectReplacement() async throws {
    let e = AudioEnvironment()
    try await e.audio.activate()
    let generation = try #require(e.audio.generation)
    let old = try e.audio.acquireCapture(admission: .foreground)
    e.audio.releaseCapture(old)
    e.audio.deactivate()
    try await e.audio.activate()
    let replacement = try e.audio.acquireCapture(admission: .foreground)
    e.audio.releaseCapture(old)
    e.audio.deactivate(generation: generation)
    #expect(e.audio.ownsAudioSession)
    #expect(e.audio.hasActivationIntent)
    #expect(!e.audio.admits(generation))
    e.audio.releaseCapture(replacement)
    #expect(e.driver.calls == ["capture", "release", "capture", "release"])
  }

  @Test func stoppedPiPOrLostPermissionNeverAdmitsBackgroundCapture() async throws {
    let e = AudioEnvironment()
    try await e.audio.activate()
    let generation = try #require(e.audio.generation)
    e.foreground = false; e.pip = false
    #expect(throws: VoiceFailure.self) { _ = try e.audio.acquireCapture(admission: .keyboard(generation)) }
    e.pip = true; e.permission = false
    #expect(throws: VoiceFailure.self) { _ = try e.audio.acquireCapture(admission: .keyboard(generation)) }
    #expect(e.driver.calls.isEmpty)
  }

  @Test func mediaResetAndExplicitStopNeverStartAudioAutomatically() async throws {
    let e = AudioEnvironment()
    try await e.audio.activate()
    let generation = e.audio.generation
    e.audio.handle(Notification(name: AVAudioSession.mediaServicesWereLostNotification))
    #expect(e.audio.generation == nil)
    e.audio.handle(Notification(name: AVAudioSession.mediaServicesWereResetNotification))
    #expect(e.audio.generation == generation)
    e.audio.deactivate()
    e.audio.handle(Notification(name: UIApplication.protectedDataDidBecomeAvailableNotification))
    #expect(!e.audio.hasActivationIntent)
    #expect(e.driver.calls.isEmpty)
  }

  @Test func failedIdleReleaseIsRetriedWithoutReactivation() async throws {
    let e = AudioEnvironment()
    try await e.audio.activate()
    try e.audio.preparePiPStart()
    e.driver.failRelease = true
    e.audio.settlePiPStart(pipActive: false)
    #expect(e.audio.ownsAudioSession)
    #expect(!e.audio.isReady)
    e.driver.failRelease = false
    try await Task.sleep(for: .milliseconds(250))
    #expect(!e.audio.ownsAudioSession)
    #expect(e.driver.calls == ["preparePiP", "release", "release"])
  }

  @Test func delayedReleaseCannotDeactivateReplacementCapture() async throws {
    let e = AudioEnvironment()
    try await e.audio.activate()
    try e.audio.preparePiPStart()
    e.driver.failRelease = true
    e.audio.settlePiPStart(pipActive: false)
    e.driver.failRelease = false
    let token = try e.audio.acquireCapture(admission: .foreground)
    try await Task.sleep(for: .milliseconds(250))
    #expect(e.audio.ownsAudioSession)
    #expect(e.driver.calls == ["preparePiP", "release", "capture"])
    e.audio.releaseCapture(token)
    #expect(!e.audio.ownsAudioSession)
  }
}

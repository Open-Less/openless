import Foundation
import OpenLessShared
import XCTest
import os
@testable import OpenLess

nonisolated final class AudioSessionActivationSpy: AudioSessionDriver, Sendable {
  private let counts = OSAllocatedUnfairLock<(activate: Int, deactivate: Int)>(initialState: (0, 0))
  var activateCount: Int { counts.withLock { $0.activate } }
  var deactivateCount: Int { counts.withLock { $0.deactivate } }
  func isPhoneCallActive() -> Bool { false }
  func activate(_ role: AudioSessionRole) {
    counts.withLock { $0.activate += 1 }
  }
  func deactivate() {
    counts.withLock { $0.deactivate += 1 }
  }
}

/// Host App permission-layer tests using injected permission and audio-session drivers.
nonisolated final class IOSPermissionLayerTests: XCTestCase {
  @MainActor
  func testOnDemandAudioControllerNeverPretendsAuthorizedWhenUndeterminedOrDenied() async {
    let driver = AudioSessionActivationSpy()
    let audioSession = AudioSessionCoordinator(driver: driver)

    let pendingPerms = MockPermissionPort(microphone: .notDetermined)
    let pendingAudio = OnDemandAudioController(permissions: pendingPerms, audioSession: audioSession)
    XCTAssertFalse(pendingAudio.isMicrophoneAuthorized)
    do {
      try await pendingAudio.startCapture(onPCM: { _ in })
      XCTFail("IPC must not present a permission sheet")
    } catch {
      XCTAssertEqual(error.localizedDescription, VoiceFailure.authorizationPending.localizedDescription)
      XCTAssertEqual(pendingPerms.microphoneRequestCount, 0)
    }

    let deniedPerms = MockPermissionPort(microphone: .denied)
    let deniedAudio = OnDemandAudioController(permissions: deniedPerms, audioSession: audioSession)
    XCTAssertFalse(deniedAudio.isMicrophoneAuthorized)
    do {
      try await deniedAudio.startCapture(onPCM: { _ in })
      XCTFail("Expected denied microphone to fail without starting capture")
    } catch let failure as VoiceFailure {
      XCTAssertEqual(failure.localizedDescription, VoiceFailure.microphonePermissionDenied.localizedDescription)
    } catch {
      XCTFail("Unexpected error: \(error)")
    }
    XCTAssertEqual(deniedPerms.microphoneRequestCount, 0)

    let restrictedPerms = MockPermissionPort(microphone: .restricted)
    let restrictedAudio = OnDemandAudioController(permissions: restrictedPerms, audioSession: audioSession)
    XCTAssertFalse(restrictedAudio.isMicrophoneAuthorized)
    do {
      try await restrictedAudio.startCapture(onPCM: { _ in })
      XCTFail("Expected restricted microphone to fail without starting capture")
    } catch let failure as VoiceFailure {
      XCTAssertEqual(failure.localizedDescription, VoiceFailure.microphonePermissionRestricted.localizedDescription)
    } catch {
      XCTFail("Unexpected error: \(error)")
    }

    XCTAssertEqual(driver.activateCount, 0, "Unauthorized capture attempts must never activate AVAudioSession")
    XCTAssertEqual(driver.deactivateCount, 0, "Unauthorized capture attempts must never deactivate AVAudioSession")
  }

  @MainActor
  func testOnDemandAudioControllerCancellationRecoversForNextAttempt() async {
    let driver = AudioSessionActivationSpy()
    let audioSession = AudioSessionCoordinator(driver: driver)
    let perms = MockPermissionPort(microphone: .notDetermined)
    let audio = OnDemandAudioController(permissions: perms, audioSession: audioSession)
    let attempt = Task { @MainActor in try await audio.startCapture(onPCM: { _ in }) }
    attempt.cancel()
    do {
      try await attempt.value
      XCTFail("Expected CancellationError to map to VoiceFailure.cancelled")
    } catch let failure as VoiceFailure {
      XCTAssertEqual(failure.localizedDescription, VoiceFailure.cancelled.localizedDescription)
    } catch {
      XCTFail("Unexpected error: \(error)")
    }

    // Next attempt must not stay wedged in `isStarting` (must invoke permissions again, not throw invalidTransition).
    perms.snapshot.microphone = .denied
    do {
      try await audio.startCapture(onPCM: { _ in })
      XCTFail("Expected second attempt to reach permission check")
    } catch let failure as VoiceFailure {
      XCTAssertEqual(failure.localizedDescription, VoiceFailure.microphonePermissionDenied.localizedDescription)
    } catch {
      XCTFail("Unexpected error: \(error)")
    }
    XCTAssertEqual(perms.microphoneRequestCount, 0)
  }

  @MainActor
  func testNativeSpeechServiceOnlyChecksSpeechPermissionForAppleSpeech() async throws {
    let dir = FileManager.default.temporaryDirectory
      .appendingPathComponent("ol-speech-perm-\(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: dir) }

    let perms = MockPermissionPort(
      microphone: .granted,
      speechRecognition: .required(.denied)
    )
    let service = NativeSpeechService(
      bundleCoreMLDirectory: nil,
      bundleModelDirectory: nil,
      downloadedModelDirectory: dir,
      permissions: perms
    )

    // SenseVoice must NEVER query or request Apple Speech Recognition permission.
    let svAvailability = await service.engineAvailability(for: .senseVoice, locale: "auto")
    XCTAssertEqual(svAvailability, .modelMissing)
    XCTAssertEqual(perms.speechQueryCount, 0)
    XCTAssertEqual(perms.speechRequestCount, 0)

    // Apple Speech queries read-only and reports exact denied status without prompting.
    let appleAvailability = await service.engineAvailability(for: .appleSpeechAnalyzer, locale: "zh-Hans")
    XCTAssertEqual(appleAvailability, .needsPermission(.denied))
    XCTAssertEqual(perms.speechQueryCount, 1)
    XCTAssertEqual(perms.speechRequestCount, 0)

    // Preparing Apple Speech explicitly requests permission and fails cleanly on denial.
    do {
      try await service.prepareEngine(.appleSpeechAnalyzer, locale: "zh-Hans", allowDownload: false)
      XCTFail("Expected speechPermissionDenied")
    } catch let failure as VoiceFailure {
      XCTAssertEqual(failure.localizedDescription, VoiceFailure.speechPermissionDenied.localizedDescription)
    }
    XCTAssertEqual(perms.speechRequestCount, 1)
  }

  @MainActor
  func testForegroundTrialRequestsPermissionsBeforeTheWatchdogAndStopsOnDenial() async {
    let permissions = MockPermissionPort(microphone: .notDetermined, speechRecognition: .required(.notDetermined))
    permissions.nextMicrophoneRequestResult = .success(.denied)
    let voice = VoiceSessionUseCase(
      core: MockCoreControlPort(), mailbox: MockVoiceMailboxPort(),
      liveness: MockHostLivenessPort(), audio: MockAudioRuntimePort(),
      speech: MockNativeSpeechPort(), stagedAudio: MockStagedAudioPort(), permissions: permissions
    )
    await voice.startVoiceTrial()
    XCTAssertEqual(permissions.microphoneRequestCount, 1)
    XCTAssertEqual(permissions.speechRequestCount, 0)
    XCTAssertFalse(voice.phase.isBusy)
    permissions.nextMicrophoneRequestResult = .success(.granted)
    permissions.nextSpeechRequestResult = .success(.denied)
    await voice.startVoiceTrial()
    XCTAssertEqual(permissions.speechRequestCount, 1)
    XCTAssertFalse(voice.phase.isBusy)
    XCTAssertEqual(voice.errorMessage, VoiceFailure.speechPermissionDenied.localizedDescription)
  }

  @MainActor
  func testVoiceSessionUseCaseUpdatesSpeechRequirementWhenSwitchingLocalEngine() async {
    let perms = MockPermissionPort(
      microphone: .granted,
      speechRecognition: .required(.notDetermined)
    )
    let useCase = VoiceSessionUseCase(
      core: MockCoreControlPort(),
      mailbox: MockVoiceMailboxPort(),
      liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(),
      speech: MockNativeSpeechPort(),
      stagedAudio: MockStagedAudioPort(),
      permissions: perms
    )

    await useCase.selectLocalEngine(.senseVoice)
    XCTAssertEqual(perms.snapshot.speechRecognition, .notRequired)

    await useCase.selectLocalEngine(.appleSpeechAnalyzer)
    XCTAssertTrue(perms.snapshot.speechRecognition.isRequired)
  }
}

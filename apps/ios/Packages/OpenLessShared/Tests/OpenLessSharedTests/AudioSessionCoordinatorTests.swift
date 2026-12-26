import Dispatch
import Foundation
import os
import Testing
@testable import OpenLessShared

private final class TestAudioDriver: AudioSessionDriver, Sendable {
  enum Operation: Equatable {
    case activate(AudioSessionRole)
    case deactivate
    case revoked(AudioSessionRevocationReason)
    case reset
  }

  struct State: Sendable {
    var operations: [Operation] = []
    var events: (@Sendable (AudioSessionEvent) -> Void)?
    var phoneCall = false
    var resetDuringCallCheck = false
    var duringActivation: (@Sendable () -> Void)?
    var activationError: (any Error)?
    var isActive = false
    var ranAudioOperationOnMainThread = false
    var remainingDeactivationFailures = 0
  }

  enum Failure: Error { case activation, deactivation }
  let state = OSAllocatedUnfairLock(initialState: State())

  func startObserving(_ receive: @escaping @Sendable (AudioSessionEvent) -> Void) {
    state.withLock { $0.events = receive }
  }

  func stopObserving() {
    state.withLock { $0.events = nil }
  }

  func isPhoneCallActive() -> Bool {
    let (inCall, reset) = state.withLock { ($0.phoneCall, $0.resetDuringCallCheck) }
    if reset { post(.mediaServicesReset) }
    return inCall
  }

  func activate(_ role: AudioSessionRole) throws {
    let (duringActivation, activationError) = state.withLock { state in
      state.operations.append(.activate(role))
      state.ranAudioOperationOnMainThread = state.ranAudioOperationOnMainThread || Thread.isMainThread
      return (state.duringActivation, state.activationError)
    }
    duringActivation?()
    if let activationError { throw activationError }
    state.withLock { $0.isActive = true }
  }

  func deactivate() throws {
    try state.withLock {
      $0.operations.append(.deactivate)
      $0.ranAudioOperationOnMainThread = $0.ranAudioOperationOnMainThread || Thread.isMainThread
      if $0.remainingDeactivationFailures > 0 {
        $0.remainingDeactivationFailures -= 1
        throw Failure.deactivation
      }
      $0.isActive = false
    }
  }

  func post(_ event: AudioSessionEvent) {
    let receive = state.withLock { state in
      switch event {
      case .interrupted, .mediaServicesReset: state.isActive = false
      case .oldOutputUnavailable: break
      }
      return state.events
    }
    receive?(event)
  }

  func record(_ operation: Operation) {
    state.withLock { $0.operations.append(operation) }
  }

  var operations: [Operation] { state.withLock { $0.operations } }
}

@Suite("Host audio session arbitration", .timeLimit(.minutes(1)))
@MainActor
struct AudioSessionCoordinatorTests {
  @Test func idleResetAndCloseHaveNoAudioIO() async {
    let driver = TestAudioDriver()
    let session = AudioSessionCoordinator(driver: driver)
    let (resets, observed) = AsyncStream<Void>.makeStream()
    session.onMediaServicesReset = { observed.yield(()) }

    driver.post(.interrupted)
    driver.post(.oldOutputUnavailable)
    driver.post(.mediaServicesReset)
    var reset = resets.makeAsyncIterator()
    _ = await reset.next()
    await session.close()
    #expect(driver.operations.isEmpty)
  }

  @Test func recordingStopsPlaybackBeforeChangingTheSession() async throws {
    let driver = TestAudioDriver()
    let session = AudioSessionCoordinator(driver: driver)
    let playback = try await session.acquire(.historyPlayback) { driver.record(.revoked($0)) }
    let recording = try await session.acquire(.recording) { driver.record(.revoked($0)) }

    for blockedRole in [AudioSessionRole.historyPlayback, .recording] {
      await #expect(throws: AudioSessionCoordinatorError.busyRecording) {
        _ = try await session.acquire(blockedRole) { _ in }
      }
    }
    await session.release(playback)
    #expect(session.activeRole == .recording)
    await session.release(recording)

    #expect(driver.operations == [
      .activate(.historyPlayback), .revoked(.preempted), .deactivate,
      .activate(.recording), .deactivate,
    ])
    #expect(!driver.state.withLock { $0.ranAudioOperationOnMainThread })
    #expect(!driver.state.withLock { $0.isActive })
  }

  @Test func knownCallPreservesCurrentPlayback() async throws {
    let driver = TestAudioDriver()
    let session = AudioSessionCoordinator(driver: driver)
    let playback = try await session.acquire(.historyPlayback) { driver.record(.revoked($0)) }
    driver.state.withLock { $0.phoneCall = true }

    await #expect(throws: AudioSessionCoordinatorError.phoneCallActive) {
      _ = try await session.acquire(.recording) { _ in }
    }
    #expect(session.activeRole == .historyPlayback)
    #expect(driver.operations == [.activate(.historyPlayback)])
    await session.release(playback)
  }

  @Test func resetDuringCallCheckIsHandledBeforeNewActivation() async throws {
    let driver = TestAudioDriver()
    driver.state.withLock { $0.resetDuringCallCheck = true }
    let session = AudioSessionCoordinator(driver: driver)
    session.onMediaServicesReset = { driver.record(.reset) }
    let lease = try await session.acquire(.recording) { driver.record(.revoked($0)) }

    #expect(session.activeRole == .recording)
    #expect(driver.operations == [.reset, .activate(.recording)])
    await session.release(lease)
    #expect(!driver.state.withLock { $0.isActive })
  }

  @Test(arguments: [
    (AudioSessionCoordinatorError.phoneCallActive as any Error, AudioSessionCoordinatorError.phoneCallActive),
    (TestAudioDriver.Failure.activation, .activationFailed),
  ])
  func activationFailureMapsErrorAndAllowsRetry(
    thrown: any Error,
    expected: AudioSessionCoordinatorError
  ) async throws {
    let driver = TestAudioDriver()
    let session = AudioSessionCoordinator(driver: driver)
    driver.state.withLock { $0.activationError = thrown }

    await #expect(throws: expected) {
      _ = try await session.acquire(.recording) { driver.record(.revoked($0)) }
    }
    #expect(session.activeRole == nil)
    #expect(!driver.state.withLock { $0.isActive })
    #expect(driver.operations == [.activate(.recording)])

    driver.state.withLock { $0.activationError = nil }
    let retry = try await session.acquire(.recording) { _ in }
    #expect(session.activeRole == .recording)
    await session.release(retry)
    #expect(driver.operations == [.activate(.recording), .activate(.recording), .deactivate])
  }

  @Test func consecutiveHistoryPlaybacksPreemptAndIgnoreStaleReleases() async throws {
    let driver = TestAudioDriver()
    let session = AudioSessionCoordinator(driver: driver)
    let revoked = OSAllocatedUnfairLock<[String]>(initialState: [])

    let first = try await session.acquire(.historyPlayback) {
      revoked.withLock { $0.append("first") }
      driver.record(.revoked($0))
    }
    let second = try await session.acquire(.historyPlayback) {
      revoked.withLock { $0.append("second") }
      driver.record(.revoked($0))
    }
    let third = try await session.acquire(.historyPlayback) {
      revoked.withLock { $0.append("third") }
      driver.record(.revoked($0))
    }

    await session.release(first)
    await session.release(second)
    #expect(session.activeRole == .historyPlayback)
    #expect(driver.state.withLock { $0.isActive })
    #expect(revoked.withLock { $0 } == ["first", "second"])

    await session.release(third)
    #expect(session.activeRole == nil)
    #expect(!driver.state.withLock { $0.isActive })
    #expect(revoked.withLock { $0 } == ["first", "second"])
    #expect(driver.operations == [
      .activate(.historyPlayback), .revoked(.preempted), .deactivate,
      .activate(.historyPlayback), .revoked(.preempted), .deactivate,
      .activate(.historyPlayback), .deactivate,
    ])
  }

  @Test(arguments: [
    (AudioSessionRole.recording, AudioSessionEvent.mediaServicesReset, AudioSessionCoordinatorError.mediaServicesReset),
    (.recording, .interrupted, .interrupted),
    (.historyPlayback, .oldOutputUnavailable, .routeUnavailable),
  ])
  func eventInsideActivationRollsBackAndAllowsRetry(
    role: AudioSessionRole,
    event: AudioSessionEvent,
    expectedError: AudioSessionCoordinatorError
  ) async throws {
    let driver = TestAudioDriver()
    let session = AudioSessionCoordinator(driver: driver)
    session.onMediaServicesReset = { driver.record(.reset) }
    driver.state.withLock { $0.duringActivation = { [weak driver] in driver?.post(event) } }

    await #expect(throws: expectedError) {
      _ = try await session.acquire(role) { driver.record(.revoked($0)) }
    }
    let rollbackOperations: [TestAudioDriver.Operation] =
      if case .mediaServicesReset = event {
        [.activate(role), .reset, .deactivate]
      } else {
        [.activate(role), .deactivate]
      }
    #expect(session.activeRole == nil)
    #expect(driver.operations == rollbackOperations)
    #expect(!driver.state.withLock { $0.isActive })

    driver.state.withLock { $0.duringActivation = nil }
    let retry = try await session.acquire(role) { _ in }
    #expect(session.activeRole == role)
    await session.release(retry)
    #expect(session.activeRole == nil)
    #expect(!driver.state.withLock { $0.isActive })
    #expect(driver.operations == rollbackOperations + [.activate(role), .deactivate])
  }

  @Test func cancelledActivationReleasesBeforeAnotherRequest() async throws {
    let driver = TestAudioDriver()
    let session = AudioSessionCoordinator(driver: driver)
    let (started, signal) = AsyncStream<Void>.makeStream()
    let proceed = DispatchSemaphore(value: 0)
    driver.state.withLock { state in
      state.duringActivation = {
        signal.yield(())
        proceed.wait()
      }
    }

    let attempt = Task { try await session.acquire(.recording) { driver.record(.revoked($0)) } }
    var start = started.makeAsyncIterator()
    _ = await start.next()
    attempt.cancel()
    driver.state.withLock { $0.duringActivation = nil }
    proceed.signal()
    await #expect(throws: CancellationError.self) { _ = try await attempt.value }

    let next = try await session.acquire(.historyPlayback) { _ in }
    #expect(driver.operations == [.activate(.recording), .deactivate, .activate(.historyPlayback)])
    await session.release(next)
  }

  @Test func interruptionWithoutEndStillAllowsExplicitRecordingRestart() async throws {
    let driver = TestAudioDriver()
    let session = AudioSessionCoordinator(driver: driver)
    let first = try await session.acquire(.recording) { driver.record(.revoked($0)) }
    driver.post(.interrupted)
    let retry = try await session.acquire(.recording) { driver.record(.revoked($0)) }

    await session.release(first)
    #expect(session.activeRole == .recording)
    #expect(driver.operations == [.activate(.recording), .revoked(.interrupted), .activate(.recording)])
    await session.release(retry)
  }

  @Test func disconnectedOutputStopsPlaybackAndLeavesRecordingAlone() async throws {
    let driver = TestAudioDriver()
    let session = AudioSessionCoordinator(driver: driver)
    _ = try await session.acquire(.historyPlayback) { driver.record(.revoked($0)) }
    driver.post(.oldOutputUnavailable)
    let recording = try await session.acquire(.recording) { driver.record(.revoked($0)) }

    #expect(driver.operations == [
      .activate(.historyPlayback), .revoked(.routeUnavailable), .deactivate, .activate(.recording),
    ])
    driver.post(.oldOutputUnavailable)
    await session.release(recording)
    #expect(driver.operations.last == .deactivate)
    #expect(driver.operations.filter { $0 == .revoked(.routeUnavailable) }.count == 1)
  }

  @Test func failedDeactivationStaysPendingAndIsRetriedBeforeActivation() async throws {
    let driver = TestAudioDriver()
    let session = AudioSessionCoordinator(driver: driver)
    let first = try await session.acquire(.recording) { _ in }
    driver.state.withLock { $0.remainingDeactivationFailures = 1 }
    await session.release(first)

    let second = try await session.acquire(.historyPlayback) { _ in }
    #expect(driver.operations == [
      .activate(.recording), .deactivate, .deactivate, .activate(.historyPlayback),
    ])
    await session.release(second)
  }

  @Test func closeStopsTheOwnerBeforeDeactivatingAndRejectsNewRequests() async throws {
    let driver = TestAudioDriver()
    let session = AudioSessionCoordinator(driver: driver)
    _ = try await session.acquire(.recording) { driver.record(.revoked($0)) }

    await session.close()
    await #expect(throws: AudioSessionCoordinatorError.closed) {
      _ = try await session.acquire(.historyPlayback) { _ in }
    }
    #expect(driver.operations == [.activate(.recording), .revoked(.closed), .deactivate])
    #expect(!driver.state.withLock { $0.isActive })
  }
}

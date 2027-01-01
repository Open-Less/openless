import AVFoundation
import Combine
import Dispatch
import Foundation
import OpenLessShared
import os

/// Only the driver's serial audio queue waits. Playback and coordination run on MainActor.
private nonisolated final class RecordingDriver: AudioSessionDriver {
  enum Step { case activate, deactivate }

  final class Pause: Sendable {
    let step: Step
    let failure: AudioSessionCoordinatorError?
    private let entered = AsyncStream<Void>.makeStream()
    private let resume = DispatchSemaphore(value: 0)

    init(_ step: Step, failure: AudioSessionCoordinatorError?) {
      self.step = step
      self.failure = failure
    }

    func waitForEntry() async {
      var iterator = entered.stream.makeAsyncIterator()
      _ = await iterator.next()
    }

    func blockAudioQueue() {
      entered.continuation.yield(())
      resume.wait()
    }

    func proceed() { resume.signal() }
  }

  private let pending = OSAllocatedUnfairLock<Pause?>(initialState: nil)
  private let log = OSAllocatedUnfairLock<[AudioSessionRole?]>(initialState: [])
  private let changes = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingNewest(1))
  var operations: [AudioSessionRole?] { log.withLock { $0 } }

  func pauseNext(_ step: Step, failure: AudioSessionCoordinatorError? = nil) -> Pause {
    let pause = Pause(step, failure: failure)
    pending.withLock {
      precondition($0 == nil)
      $0 = pause
    }
    return pause
  }

  func isPhoneCallActive() -> Bool { false }
  func activate(_ role: AudioSessionRole) throws { try record(role) }
  func deactivate() throws { try record(nil) }

  private func record(_ role: AudioSessionRole?) throws {
    precondition(!Thread.isMainThread)
    let step: Step = role == nil ? .deactivate : .activate
    let pause = pending.withLock { next -> Pause? in
      guard next?.step == step else { return nil }
      defer { next = nil }
      return next
    }
    pause?.blockAudioQueue()
    log.withLock { $0.append(role) }
    changes.continuation.yield(())
    if let failure = pause?.failure { throw failure }
  }

  func expectOperations(_ expected: [AudioSessionRole?]) async {
    var iterator = changes.stream.makeAsyncIterator()
    while operations.count < expected.count { _ = await iterator.next() }
    log.withLock {
      precondition($0 == expected, "Unexpected audio operations: \($0)")
      $0.removeAll()
    }
  }
}

/// Use a real decoder and its weak delegate slot without starting audio hardware.
private nonisolated final class SilentPlayer: AVAudioPlayer {
  var canStart = true
  override func play() -> Bool { canStart }
  override func stop() {}
}

@main
struct HistoryAudioSmoke {
  static func main() async throws {
    let timeout = Task.detached {
      try await Task.sleep(for: .seconds(5))
      fatalError("Timed out waiting for history playback cleanup")
    }
    defer { timeout.cancel() }
    let driver = RecordingDriver()
    let session = AudioSessionCoordinator(driver: driver)
    let player = HistoryAudioPlayer(audioSession: session)
    let missing = FileManager.default.temporaryDirectory
      .appendingPathComponent(UUID().uuidString).appendingPathComponent("missing.m4a")
    precondition(!FileManager.default.fileExists(atPath: missing.path))

    // Start synchronously so we can check the state before unblocking the audio queue.
    func beginPlayback() -> () async -> String {
      let (errors, continuation) = AsyncStream<String>.makeStream()
      let observer = player.$error.dropFirst().compactMap { $0 }.sink { continuation.yield($0) }
      player.togglePlay(url: missing)
      precondition(player.error == nil, "Playback request was swallowed by a previous attempt")
      return {
        defer { observer.cancel() }
        for await message in errors { return message }
        fatalError("Playback failed without notifying the user")
      }
    }

    func attemptPlayback() async -> String {
      let waitForError = beginPlayback()
      return await waitForError()
    }

    func verifyRecording() async throws {
      let lease = try await session.acquire(.recording) { _ in fatalError("Late activation") }
      await session.release(lease)
      precondition(!player.isPlaying && session.activeRole == nil)
    }

    let recording = try await session.acquire(.recording) { _ in
      fatalError("History playback preempted recording")
    }
    let busy = await attemptPlayback()
    precondition(busy == AudioSessionCoordinatorError.busyRecording.localizedDescription)
    precondition(session.activeRole == .recording && driver.operations == [.recording])
    await session.release(recording)
    await driver.expectOperations([.recording, nil])

    // Retry and cancel before the previous failed playback finishes releasing its lease.
    let cleanup = driver.pauseNext(.deactivate)
    let missingMessage = await attemptPlayback()
    precondition(!missingMessage.isEmpty && missingMessage != busy)
    await cleanup.waitForEntry()
    player.togglePlay(url: missing)
    precondition(player.error == nil)
    player.togglePlay(url: missing)
    cleanup.proceed()
    try await verifyRecording()
    precondition(player.error == nil)
    await driver.expectOperations([.historyPlayback, nil, .recording, nil])

    let retryCleanup = driver.pauseNext(.deactivate)
    let firstError = await attemptPlayback()
    precondition(firstError == missingMessage)
    await retryCleanup.waitForEntry()
    let waitForRetry = beginPlayback()
    retryCleanup.proceed()
    let retryError = await waitForRetry()
    precondition(retryError == missingMessage)
    await driver.expectOperations([.historyPlayback, nil, .historyPlayback, nil])
    precondition(!player.isPlaying && session.activeRole == nil)

    let activation = driver.pauseNext(.activate)
    player.togglePlay(url: missing)
    await activation.waitForEntry()
    player.togglePlay(url: missing)
    activation.proceed()
    try await verifyRecording()
    precondition(player.error == nil)
    await driver.expectOperations([.historyPlayback, nil, .recording, nil])

    // A failed activation from the cancelled revision must not replace the next error.
    let lateFailure = driver.pauseNext(.activate, failure: .activationFailed)
    player.togglePlay(url: missing)
    await lateFailure.waitForEntry()
    player.stop()
    let waitForNewAttempt = beginPlayback()
    lateFailure.proceed()
    let newError = await waitForNewAttempt()
    precondition(newError == missingMessage)
    precondition(newError != AudioSessionCoordinatorError.activationFailed.localizedDescription)
    try await verifyRecording()
    precondition(!player.isPlaying && player.error == newError && session.activeRole == nil)
    await driver.expectOperations([.historyPlayback, .historyPlayback, nil, .recording, nil])
    try await verifyCallbacks(session, driver: driver, url: missing)
    await session.close()
    precondition(session.activeRole == nil && driver.operations.isEmpty)
    print("History playback passed recording exclusion, missing file recovery, immediate retry, cancellation and delegate reuse.")
  }

  private static func verifyCallbacks(
    _ session: AudioSessionCoordinator, driver: RecordingDriver, url: URL
  ) async throws {
    // PCM WAV, one silent 16-bit sample at 16 kHz.
    let wav = Data([
      82, 73, 70, 70, 38, 0, 0, 0, 87, 65, 86, 69, 102, 109, 116, 32,
      16, 0, 0, 0, 1, 0, 1, 0, 128, 62, 0, 0, 0, 125, 0, 0, 2, 0, 16, 0,
      100, 97, 116, 97, 2, 0, 0, 0, 0, 0
    ])
    let audio = try SilentPlayer(data: wav)
    let history = HistoryAudioPlayer(audioSession: session) { _ in audio }
    let changes = AsyncStream<Bool>.makeStream()
    let observer = history.$isPlaying.dropFirst().sink { changes.continuation.yield($0) }
    defer { observer.cancel() }
    func expectPlaying(_ expected: Bool) async {
      var events = changes.stream.makeAsyncIterator()
      let changed = await events.next()
      precondition(changed == expected && history.isPlaying == expected)
    }

    history.togglePlay(url: url)
    await expectPlaying(true)
    let previous = audio.delegate!
    history.stop()
    await expectPlaying(false)
    history.togglePlay(url: url)
    await expectPlaying(true)
    let current = audio.delegate!
    precondition(previous !== current)
    previous.audioPlayerDecodeErrorDidOccur?(audio, error: AudioSessionCoordinatorError.interrupted)
    current.audioPlayerDidFinishPlaying?(audio, successfully: true)
    await expectPlaying(false)
    precondition(audio.delegate == nil && history.error == nil)
    await driver.expectOperations([.historyPlayback, nil, .historyPlayback, nil])

    history.togglePlay(url: url)
    await expectPlaying(true)
    let failure = AudioSessionCoordinatorError.routeUnavailable
    audio.delegate?.audioPlayerDecodeErrorDidOccur?(audio, error: failure)
    await expectPlaying(false)
    precondition(history.error == failure.localizedDescription)
    audio.canStart = false
    history.togglePlay(url: url)
    precondition(history.error == nil)
    await driver.expectOperations([.historyPlayback, nil, .historyPlayback, nil])
    precondition(!history.isPlaying && audio.delegate == nil && history.error != nil)
    precondition(session.activeRole == nil)

    // Dismissing the detail screen must also relinquish a live playback lease.
    audio.canStart = true
    var detail: HistoryAudioPlayer? = HistoryAudioPlayer(audioSession: session) { _ in audio }
    let started = AsyncStream<Bool>.makeStream()
    let playback = detail!.$isPlaying.dropFirst().sink { started.continuation.yield($0) }
    detail?.togglePlay(url: url)
    var notifications = started.stream.makeAsyncIterator()
    let active = await notifications.next()
    precondition(active == true && session.activeRole == .historyPlayback)
    playback.cancel()
    detail = nil
    await driver.expectOperations([.historyPlayback, nil])
    precondition(audio.delegate == nil && session.activeRole == nil)
  }
}

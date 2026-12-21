import Combine
import Foundation
import OpenLessShared
import os

/// The player is real. This driver never opens a hardware session.
private nonisolated final class RecordingDriver: AudioSessionDriver {
  private let log = OSAllocatedUnfairLock<[AudioSessionRole?]>(initialState: [])
  private let completions = AsyncStream<Void>.makeStream()
  var operations: [AudioSessionRole?] { log.withLock { $0 } }

  func isPhoneCallActive() -> Bool { false }
  func activate(_ role: AudioSessionRole) {
    precondition(!Thread.isMainThread)
    log.withLock { $0.append(role) }
  }
  func deactivate() {
    precondition(!Thread.isMainThread)
    log.withLock { $0.append(nil) }
    completions.continuation.yield(())
  }

  func waitForReleases(_ count: Int) async {
    for await _ in completions.stream {
      if operations.filter({ $0 == nil }).count == count { return }
    }
  }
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

    func attemptPlayback() async -> String {
      let (errors, continuation) = AsyncStream<String>.makeStream()
      let observer = player.$error.dropFirst().compactMap { $0 }.sink { continuation.yield($0) }
      defer { observer.cancel() }
      player.togglePlay(url: missing)
      for await message in errors { return message }
      fatalError("Playback failed without notifying the user")
    }

    let recording = try await session.acquire(.recording) { _ in
      fatalError("History playback preempted recording")
    }
    let busy = await attemptPlayback()
    precondition(busy == AudioSessionCoordinatorError.busyRecording.localizedDescription)
    precondition(session.activeRole == .recording && driver.operations == [.recording])
    await session.release(recording)

    let missingMessage = await attemptPlayback()
    precondition(!missingMessage.isEmpty && missingMessage != busy)
    await driver.waitForReleases(2)
    precondition(!player.isPlaying && session.activeRole == nil)
    precondition(driver.operations == [.recording, nil, .historyPlayback, nil])

    player.togglePlay(url: missing)
    player.togglePlay(url: missing)
    let next = try await session.acquire(.recording) { _ in fatalError("Late activation") }
    await session.release(next)
    await session.close()
    precondition(!player.isPlaying && player.error == nil)
    precondition(driver.operations == [.recording, nil, .historyPlayback, nil, .recording, nil])
    print("History playback passed recording exclusion, missing file recovery and rapid cancellation.")
  }
}

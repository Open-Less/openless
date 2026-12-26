import AVFoundation
import Combine
import Foundation
import OpenLessShared

/// Plays retained history audio recordings through the single `AudioSessionCoordinator`.
/// Never calls `AVAudioSession.sharedInstance()` directly, never blocks `@MainActor` on
/// session activation/deactivation, and guarantees mutual exclusion with active recording.
@MainActor
final class HistoryAudioPlayer: ObservableObject {
  @Published private(set) var isPlaying = false
  @Published private(set) var currentTime: TimeInterval = 0
  @Published private(set) var duration: TimeInterval = 0
  @Published private(set) var error: String?

  private let audioSession: AudioSessionCoordinator
  private let makePlayer: (URL) throws -> AVAudioPlayer
  private var playback: Playback?
  private var playbackRevision: UInt64 = 0
  private var startTask: Task<Void, Never>?
  private var timer: Timer?

  init(
    audioSession: AudioSessionCoordinator,
    makePlayer: @escaping (URL) throws -> AVAudioPlayer = { try AVAudioPlayer(contentsOf: $0) }
  ) {
    self.audioSession = audioSession
    self.makePlayer = makePlayer
  }

  isolated deinit {
    timer?.invalidate()
    if let playback {
      let lease = playback.lease
      playback.stop()
      Task { [audioSession] in await audioSession.release(lease) }
    }
  }

  func togglePlay(url: URL) {
    if isPlaying || startTask != nil {
      stop()
      return
    }
    playbackRevision &+= 1
    let revision = playbackRevision
    error = nil
    startTask = Task { @MainActor [weak self] in
      await self?.startPlayback(url: url, revision: revision)
    }
  }

  func stop() {
    playbackRevision &+= 1
    startTask?.cancel()
    startTask = nil
    if let lease = stopLocalPlayer() {
      Task { [audioSession] in await audioSession.release(lease) }
    }
  }

  // MARK: - Internal Playback Lifecycle

  private func startPlayback(url: URL, revision: UInt64) async {
    defer {
      if playbackRevision == revision {
        startTask = nil
      }
    }

    guard playbackRevision == revision, !Task.isCancelled else { return }

    let lease: AudioSessionLease
    do {
      lease = try await audioSession.acquire(.historyPlayback) { [weak self] reason in
        self?.handleSessionRevoked(revision: revision, reason: reason)
      }
    } catch is CancellationError {
      return
    } catch {
      finishFailedStart(revision: revision, message: error.localizedDescription)
      return
    }

    // Roll back the acquired session immediately on any early exit, failure, or cancellation.
    guard playbackRevision == revision, !Task.isCancelled else {
      await audioSession.release(lease)
      return
    }

    do {
      let audioPlayer = try makePlayer(url)
      guard playbackRevision == revision, !Task.isCancelled else {
        audioPlayer.stop()
        await audioSession.release(lease)
        return
      }

      let request = Playback(player: audioPlayer, lease: lease) { [weak self] message in
        guard let self, self.playbackRevision == revision else { return }
        self.stop()
        if let message { self.error = message }
      }
      guard audioPlayer.play() else {
        request.stop()
        finishFailedStart(revision: revision, message: String(localized: "无法播放此录音"))
        await audioSession.release(lease)
        return
      }

      playback = request
      duration = audioPlayer.duration
      currentTime = 0
      isPlaying = true
      error = nil
      startTimer()
    } catch {
      finishFailedStart(revision: revision, message: error.localizedDescription)
      await audioSession.release(lease)
    }
  }

  private func finishFailedStart(revision: UInt64, message: String) {
    guard playbackRevision == revision else { return }
    // The user can retry as soon as the error is visible, even while the
    // coordinator is still deactivating the failed request's audio session.
    playbackRevision &+= 1
    startTask = nil
    error = message
  }

  private func handleSessionRevoked(
    revision: UInt64,
    reason: AudioSessionRevocationReason
  ) {
    // Ignore stale revocations after playback already stopped or moved to a newer revision.
    guard playbackRevision == revision else { return }
    playbackRevision &+= 1
    startTask?.cancel()
    startTask = nil
    _ = stopLocalPlayer()
    switch reason {
    case .mediaServicesReset:
      error = String(localized: "系统音频服务已重置，请重新播放。")
    case .routeUnavailable:
      error = AudioSessionCoordinatorError.routeUnavailable.localizedDescription
    case .interrupted, .closed, .preempted:
      break
    }
  }

  private func stopLocalPlayer() -> AudioSessionLease? {
    timer?.invalidate()
    timer = nil
    let request = playback
    playback = nil
    request?.stop()
    isPlaying = false
    currentTime = 0
    return request?.lease
  }

  private func startTimer() {
    timer?.invalidate()
    timer = Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { [weak self] _ in
      Task { @MainActor [weak self] in
        guard let self, let player = self.playback?.player else { return }
        self.currentTime = player.currentTime
      }
    }
  }

  // AVAudioPlayer holds its delegate weakly. Keep it and its lease together
  // so callbacks identify the request even when the player is reused.
  @MainActor
  private final class Playback: NSObject, AVAudioPlayerDelegate {
    let player: AVAudioPlayer
    let lease: AudioSessionLease
    private let finish: @MainActor @Sendable (String?) -> Void

    init(
      player: AVAudioPlayer,
      lease: AudioSessionLease,
      finish: @escaping @MainActor @Sendable (String?) -> Void
    ) {
      self.player = player
      self.lease = lease
      self.finish = finish
      super.init()
      player.delegate = self
    }

    func stop() {
      player.delegate = nil
      player.stop()
    }

    nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
      let message = flag ? nil : String(localized: "无法播放此录音")
      Task { @MainActor [finish] in finish(message) }
    }

    nonisolated func audioPlayerDecodeErrorDidOccur(_ player: AVAudioPlayer, error: (any Error)?) {
      let message = error?.localizedDescription ?? String(localized: "无法播放此录音")
      Task { @MainActor [finish] in finish(message) }
    }
  }
}

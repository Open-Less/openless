import AVFoundation
import Combine
import Foundation
import OpenLessShared

/// Plays retained history audio recordings through the single `AudioSessionCoordinator`.
/// Never calls `AVAudioSession.sharedInstance()` directly, never blocks `@MainActor` on
/// session activation/deactivation, and guarantees mutual exclusion with active recording.
@MainActor
final class HistoryAudioPlayer: NSObject, ObservableObject, AVAudioPlayerDelegate {
  @Published private(set) var isPlaying = false
  @Published private(set) var currentTime: TimeInterval = 0
  @Published private(set) var duration: TimeInterval = 0
  @Published private(set) var error: String?

  private let audioSession: AudioSessionCoordinator
  private var player: AVAudioPlayer?
  private var activeLease: AudioSessionLease?
  private var playbackRevision: UInt64 = 0
  private var startTask: Task<Void, Never>?
  private var timer: Timer?

  init(audioSession: AudioSessionCoordinator) {
    self.audioSession = audioSession
    super.init()
  }

  isolated deinit {
    timer?.invalidate()
    player?.stop()
    if let lease = activeLease {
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
    stopLocalPlayer()
    if let lease = activeLease {
      activeLease = nil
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
      let audioPlayer = try AVAudioPlayer(contentsOf: url)
      audioPlayer.delegate = self
      guard playbackRevision == revision, !Task.isCancelled else {
        audioPlayer.stop()
        await audioSession.release(lease)
        return
      }

      guard audioPlayer.play() else {
        audioPlayer.stop()
        finishFailedStart(revision: revision, message: String(localized: "无法播放此录音"))
        await audioSession.release(lease)
        return
      }

      player = audioPlayer
      activeLease = lease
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
    activeLease = nil
    stopLocalPlayer()
    switch reason {
    case .mediaServicesReset:
      error = String(localized: "系统音频服务已重置，请重新播放。")
    case .routeUnavailable:
      error = AudioSessionCoordinatorError.routeUnavailable.localizedDescription
    case .interrupted, .closed, .preempted:
      break
    }
  }

  private func stopLocalPlayer() {
    timer?.invalidate()
    timer = nil
    player?.delegate = nil
    player?.stop()
    player = nil
    isPlaying = false
    currentTime = 0
  }

  private func startTimer() {
    timer?.invalidate()
    timer = Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { [weak self] _ in
      Task { @MainActor [weak self] in
        guard let self, let player = self.player else { return }
        self.currentTime = player.currentTime
      }
    }
  }

  nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
    let finishedID = ObjectIdentifier(player)
    Task { @MainActor [weak self] in
      // Guard against delayed callbacks from a previous track stopping a newer playback or recording.
      guard let self, let current = self.player, ObjectIdentifier(current) == finishedID else {
        return
      }
      self.stop()
      if !flag { self.error = String(localized: "无法播放此录音") }
    }
  }

  nonisolated func audioPlayerDecodeErrorDidOccur(_ player: AVAudioPlayer, error: (any Error)?) {
    let failedID = ObjectIdentifier(player)
    let message = error?.localizedDescription ?? String(localized: "无法播放此录音")
    Task { @MainActor [weak self] in
      guard let self, let current = self.player, ObjectIdentifier(current) == failedID else {
        return
      }
      self.stop()
      self.error = message
    }
  }
}

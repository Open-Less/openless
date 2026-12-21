import AVFoundation
import Combine
import Foundation

@MainActor
final class HistoryAudioPlayer: NSObject, ObservableObject, AVAudioPlayerDelegate {
  @Published private(set) var isPlaying = false
  @Published private(set) var currentTime: TimeInterval = 0
  @Published private(set) var duration: TimeInterval = 0
  @Published private(set) var error: String?

  private var player: AVAudioPlayer?
  private var timer: Timer?

  func togglePlay(url: URL) {
    if isPlaying {
      stop()
      return
    }
    do {
      let session = AVAudioSession.sharedInstance()
      try session.setCategory(.playback, mode: .spokenAudio, options: [.duckOthers])
      try session.setActive(true)
      let audioPlayer = try AVAudioPlayer(contentsOf: url)
      audioPlayer.delegate = self
      audioPlayer.prepareToPlay()
      guard audioPlayer.play() else {
        error = "无法播放此录音"
        return
      }
      player = audioPlayer
      duration = audioPlayer.duration
      currentTime = 0
      isPlaying = true
      error = nil
      startTimer()
    } catch {
      self.error = error.localizedDescription
      stop()
    }
  }

  func stop() {
    let wasPlaying = isPlaying || player != nil
    timer?.invalidate()
    timer = nil
    player?.stop()
    player = nil
    isPlaying = false
    currentTime = 0
    if wasPlaying {
      try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }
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
    Task { @MainActor [weak self] in
      self?.stop()
    }
  }
}

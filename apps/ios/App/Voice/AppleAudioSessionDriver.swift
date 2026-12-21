import AVFoundation
import CallKit
import Foundation
import OpenLessShared
import os

nonisolated final class AppleAudioSessionDriver: AudioSessionDriver, @unchecked Sendable {
  private let callObserver = CXCallObserver()
  private let observers = OSAllocatedUnfairLock<[NSObjectProtocol]>(uncheckedState: [])
  private static let logger = Logger(subsystem: "app.openless.ios", category: "audio-session")

  func isPhoneCallActive() -> Bool {
    callObserver.calls.contains { !$0.hasEnded }
  }

  func activate(_ role: AudioSessionRole) throws {
    let session = AVAudioSession.sharedInstance()
    switch role {
    case .recording:
      try session.setCategory(.playAndRecord, mode: .default, options: [
        .mixWithOthers, .defaultToSpeaker, .allowBluetoothHFP, .allowBluetoothA2DP,
      ])
      try? session.setPreferredIOBufferDuration(0.010)
      try? session.setAllowHapticsAndSystemSoundsDuringRecording(true)
    case .historyPlayback:
      // Keep the user's music at its selected volume during playback as well as capture.
      try session.setCategory(.playback, mode: .spokenAudio, options: [.mixWithOthers])
    }

    do {
      try session.setActive(true)
    } catch let error as NSError where role == .recording
      && error.code == AVAudioSession.ErrorCode.insufficientPriority.rawValue
      && isPhoneCallActive()
    {
      throw AudioSessionCoordinatorError.phoneCallActive
    }
  }

  func deactivate() throws {
    do {
      try AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    } catch let error as NSError where error.code == AVAudioSession.ErrorCode.isBusy.rawValue {
      // AVAudioSession stops the running audio objects and deactivates even when it reports isBusy.
      Self.logger.warning("Audio objects were still running during session deactivation")
    }
  }

  func startObserving(_ receive: @escaping @Sendable (AudioSessionEvent) -> Void) {
    let center = NotificationCenter.default
    let session = AVAudioSession.sharedInstance()
    let tokens = [
      center.addObserver(forName: AVAudioSession.interruptionNotification, object: session, queue: nil) {
        notification in
        let type = notification.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt
        if type == AVAudioSession.InterruptionType.began.rawValue { receive(.interrupted) }
      },
      center.addObserver(forName: AVAudioSession.mediaServicesWereResetNotification, object: session, queue: nil) {
        _ in receive(.mediaServicesReset)
      },
      center.addObserver(forName: AVAudioSession.routeChangeNotification, object: session, queue: nil) {
        notification in
        let reason = notification.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt
        if reason == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue {
          receive(.oldOutputUnavailable)
        }
      },
    ]
    observers.withLockUnchecked { $0 = tokens }
  }

  func stopObserving() {
    let tokens = observers.withLockUnchecked { tokens in
      let current = tokens
      tokens.removeAll()
      return current
    }
    for token in tokens { NotificationCenter.default.removeObserver(token) }
  }
}

extension AudioSessionCoordinator {
  static func live() -> AudioSessionCoordinator {
    AudioSessionCoordinator(driver: AppleAudioSessionDriver())
  }
}

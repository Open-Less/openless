import KeyboardKit
import UIKit

final class KeyboardAudioInputView: UIInputView, UIInputViewAudioFeedback {
  nonisolated var enableInputClicksWhenVisible: Bool { true }
}

@MainActor
enum KeyboardClickSounds {
  static func play() { UIDevice.current.playInputClick() }
}

nonisolated final class SystemKeyboardFeedbackService: Feedback.StandardFeedbackService {
  override func triggerAudioFeedback(_ feedback: Feedback.Audio) {
    guard feedback != .none else { return }
    MainActor.assumeIsolated { KeyboardClickSounds.play() }
  }
}

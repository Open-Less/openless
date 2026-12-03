import UIKit

/// Enables the system input click only while this keyboard is on screen.
final class KeyboardAudioInputView: UIInputView, UIInputViewAudioFeedback {
  nonisolated var enableInputClicksWhenVisible: Bool { true }
}

@MainActor
enum KeyboardClickSounds {
  static func play() { UIDevice.current.playInputClick() }
}

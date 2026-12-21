import OpenLessShared
import UIKit

/// Enables the system keyboard input click sound only while this keyboard view is visible.
final class KeyboardAudioInputView: UIInputView, UIInputViewAudioFeedback {
  nonisolated var enableInputClicksWhenVisible: Bool { true }
}

/// Manages system key click sounds and configurable haptic feedback in the keyboard extension.
/// Respects both system mute switch (via `UIDevice.current.playInputClick`) and user preferences.
@MainActor
enum KeyboardClickSounds {
  private static var lightImpact: UIImpactFeedbackGenerator?
  private static var mediumImpact: UIImpactFeedbackGenerator?
  private static var heavyImpact: UIImpactFeedbackGenerator?
  private static var selectionFeedback: UISelectionFeedbackGenerator?

  static func play() {
    UIDevice.current.playInputClick()
  }

  /// Warms all active-tier Taptic Engine feedback generators when the keyboard appears
  /// so regular keys, modifiers, and candidate taps fire with zero spin-up latency.
  static func prepareForInteraction(hapticStrength: HapticFeedbackStrength) {
    guard hapticStrength != .off else { return }
    let sel = selectionFeedback ?? UISelectionFeedbackGenerator()
    selectionFeedback = sel
    sel.prepare()
    switch hapticStrength {
    case .off:
      return
    case .light:
      let light = lightImpact ?? UIImpactFeedbackGenerator(style: .light)
      lightImpact = light
      light.prepare()
    case .medium:
      let light = lightImpact ?? UIImpactFeedbackGenerator(style: .light)
      let medium = mediumImpact ?? UIImpactFeedbackGenerator(style: .medium)
      lightImpact = light
      mediumImpact = medium
      light.prepare()
      medium.prepare()
    case .heavy:
      let medium = mediumImpact ?? UIImpactFeedbackGenerator(style: .medium)
      let heavy = heavyImpact ?? UIImpactFeedbackGenerator(style: .heavy)
      mediumImpact = medium
      heavyImpact = heavy
      medium.prepare()
      heavy.prepare()
    }
  }

  static func playKeyFeedback(
    clickEnabled: Bool,
    hapticStrength: HapticFeedbackStrength,
    isModifier: Bool = false
  ) {
    if clickEnabled {
      UIDevice.current.playInputClick()
    }
    switch hapticStrength {
    case .off:
      return
    case .light:
      let generator = lightImpact ?? UIImpactFeedbackGenerator(style: .light)
      lightImpact = generator
      generator.impactOccurred(intensity: isModifier ? 0.55 : 0.42)
      generator.prepare()
    case .medium:
      if isModifier {
        let generator = mediumImpact ?? UIImpactFeedbackGenerator(style: .medium)
        mediumImpact = generator
        generator.impactOccurred(intensity: 0.72)
        generator.prepare()
      } else {
        let generator = lightImpact ?? UIImpactFeedbackGenerator(style: .light)
        lightImpact = generator
        generator.impactOccurred(intensity: 0.78)
        generator.prepare()
      }
    case .heavy:
      if isModifier {
        let generator = heavyImpact ?? UIImpactFeedbackGenerator(style: .heavy)
        heavyImpact = generator
        generator.impactOccurred(intensity: 0.95)
        generator.prepare()
      } else {
        let generator = mediumImpact ?? UIImpactFeedbackGenerator(style: .medium)
        mediumImpact = generator
        generator.impactOccurred(intensity: 0.92)
        generator.prepare()
      }
    }
  }

  static func playSelectionFeedback(hapticStrength: HapticFeedbackStrength) {
    guard hapticStrength != .off else { return }
    let generator = selectionFeedback ?? UISelectionFeedbackGenerator()
    selectionFeedback = generator
    generator.selectionChanged()
    generator.prepare()
  }

  static func playVoiceBoundaryFeedback(hapticStrength: HapticFeedbackStrength) {
    switch hapticStrength {
    case .off:
      return
    case .light:
      let generator = lightImpact ?? UIImpactFeedbackGenerator(style: .light)
      lightImpact = generator
      generator.impactOccurred(intensity: 0.65)
    case .medium:
      let generator = mediumImpact ?? UIImpactFeedbackGenerator(style: .medium)
      mediumImpact = generator
      generator.impactOccurred(intensity: 0.85)
    case .heavy:
      let generator = heavyImpact ?? UIImpactFeedbackGenerator(style: .heavy)
      heavyImpact = generator
      generator.impactOccurred(intensity: 1.0)
    }
  }

  /// Releases cached feedback generators on memory warning or view dismissal.
  static func releaseGenerators() {
    lightImpact = nil
    mediumImpact = nil
    heavyImpact = nil
    selectionFeedback = nil
  }
}

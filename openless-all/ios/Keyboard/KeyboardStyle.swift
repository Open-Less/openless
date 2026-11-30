import OpenLessShared
import UIKit

/// Native iOS keyboard visual tokens adapting cleanly between iOS 26+ and legacy iOS 16–25.
/// UIKit's input view owns the continuous system keyboard backdrop; keep canvas transparent.
enum KeyboardStyle {
  static let canvas = UIColor.clear
  static let voicePanelHeight = CGFloat(KeyboardSizing.defaultBodyHeight)

  nonisolated static let isIOS26OrNewer: Bool =
    ProcessInfo.processInfo.operatingSystemVersion.majorVersion >= 26

  // MARK: - Key Metrics
  static var keyCornerRadius: CGFloat { isIOS26OrNewer ? 10.0 : 5.0 }
  static let popupCornerRadius: CGFloat = 12.0
  static let keyHorizontalMargin: CGFloat = 3.0
  static let lowerKeyOpticalYOffset: CGFloat = -2.0
  static let returnActionDisabledAlpha: CGFloat = 0.25

  static func keyVerticalMargin(landscape: Bool) -> CGFloat {
    if landscape { return 3.5 }
    return isIOS26OrNewer ? 5.5 : 6.0
  }

  // MARK: - Fonts & Symbols
  static var detailFont: UIFont {
    UIFontMetrics(forTextStyle: .footnote).scaledFont(
      for: .systemFont(ofSize: 13), maximumPointSize: 16)
  }

  static var lowerKeyFont: UIFont {
    isIOS26OrNewer
      ? .systemFont(ofSize: 25.0)
      : .systemFont(ofSize: 25.0, weight: .light)
  }

  static let capitalKeyFont: UIFont = .systemFont(ofSize: 22.0)
  static let modifierKeyFont: UIFont = .systemFont(ofSize: 16.0)

  static func popupKeyFont(isLowercase: Bool, isDark: Bool) -> UIFont {
    let base = isLowercase ? lowerKeyFont : capitalKeyFont
    let delta: CGFloat = isDark ? 10.0 : 16.0
    return base.withSize(base.pointSize + delta)
  }

  static func keySymbolConfiguration(landscape: Bool, weight: UIImage.SymbolWeight = .regular) -> UIImage.SymbolConfiguration {
    UIImage.SymbolConfiguration(pointSize: landscape ? 19.0 : 20.0, weight: weight)
  }

  // MARK: - Keycap Colors (iOS 26+ vs Legacy iOS 16–25)
  nonisolated private static func rgb(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, a: CGFloat = 1.0) -> UIColor {
    UIColor(red: r / 255.0, green: g / 255.0, blue: b / 255.0, alpha: a)
  }

  static let key = UIColor { traits in
    let dark = traits.userInterfaceStyle == .dark
    if isIOS26OrNewer {
      return dark ? rgb(61, 61, 61) : .white
    }
    return dark ? UIColor.lightGray.withAlphaComponent(0.4) : .white
  }

  static let keyHighlighted = UIColor { traits in
    let dark = traits.userInterfaceStyle == .dark
    if isIOS26OrNewer {
      return dark ? rgb(38, 38, 38) : rgb(231, 232, 236)
    }
    return dark ? UIColor.gray.withAlphaComponent(0.3) : rgb(171, 177, 186)
  }

  static let auxiliary = UIColor { traits in
    let dark = traits.userInterfaceStyle == .dark
    if isIOS26OrNewer {
      return dark ? rgb(61, 61, 61) : .white
    }
    return dark ? UIColor.gray.withAlphaComponent(0.3) : rgb(171, 177, 186)
  }

  static let auxiliaryHighlighted = UIColor { traits in
    let dark = traits.userInterfaceStyle == .dark
    if isIOS26OrNewer {
      return dark ? rgb(38, 38, 38) : rgb(231, 232, 236)
    }
    return dark ? UIColor.lightGray.withAlphaComponent(0.4) : .white
  }

  static let shiftActive = UIColor { traits in
    let dark = traits.userInterfaceStyle == .dark
    if isIOS26OrNewer {
      return dark ? rgb(61, 61, 61) : .white
    }
    return dark ? UIColor.gray.withAlphaComponent(0.3) : .white
  }

  static let shiftTint = UIColor { traits in
    traits.userInterfaceStyle == .dark ? .white : .black
  }

  static let keyText = UIColor { traits in
    traits.userInterfaceStyle == .dark ? .white : .black
  }

  static let keySecondaryText = UIColor { traits in
    traits.userInterfaceStyle == .dark ? .lightGray : UIColor(white: 0.0, alpha: 0.35)
  }

  static let keyShadow = UIColor { traits in
    if isIOS26OrNewer {
      return .clear
    }
    return traits.userInterfaceStyle == .dark
      ? rgb(103, 106, 110, a: 0.5)
      : rgb(136, 138, 141)
  }

  static let calloutSurface = UIColor { traits in
    let dark = traits.userInterfaceStyle == .dark
    if isIOS26OrNewer {
      return dark ? rgb(83, 83, 83) : .white
    }
    return dark ? rgb(109, 109, 109) : .white
  }

  static let calloutBorder = UIColor { traits in
    if isIOS26OrNewer || traits.userInterfaceStyle == .dark {
      return .clear
    }
    return UIColor(hue: 0.595, saturation: 0.04, brightness: 0.65, alpha: 1.0)
  }

  static let longPressActive = UIColor { traits in
    let dark = traits.userInterfaceStyle == .dark
    if isIOS26OrNewer {
      return dark ? rgb(0, 145, 255) : rgb(0, 136, 255)
    }
    return rgb(31, 126, 249)
  }

  static let returnAction = UIColor.systemBlue

  static let accent = UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? rgb(0, 145, 255)
      : rgb(0, 136, 255)
  }

  static let micSurface = UIColor { traits in
    if traits.userInterfaceStyle == .dark {
      return isIOS26OrNewer
        ? rgb(42, 64, 96)
        : UIColor(red: 0.22, green: 0.34, blue: 0.55, alpha: 0.65)
    }
    return rgb(232, 242, 255)
  }

  static let micBorder = UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? rgb(0, 145, 255, a: 0.42)
      : rgb(0, 136, 255, a: 0.28)
  }

  static let micRecording = UIColor.systemRed

  static let micDivider = UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor.white.withAlphaComponent(0.16)
      : UIColor.black.withAlphaComponent(0.10)
  }
}

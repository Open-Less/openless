import OpenLessShared
import UIKit

/// UIKit's input view owns the continuous system keyboard backdrop on iOS 16+.
/// Keep content transparent; individual keys retain their own surfaces.
enum KeyboardStyle {
  static let canvas = UIColor.clear
  static let voicePanelHeight = CGFloat(KeyboardSizing.defaultBodyHeight)

  static var detailFont: UIFont {
    UIFontMetrics(forTextStyle: .footnote).scaledFont(
      for: .systemFont(ofSize: 13), maximumPointSize: 16)
  }

  static let key = UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(white: 1.0, alpha: 0.28) : .white
  }

  static let keyHighlighted = UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(white: 1.0, alpha: 0.44)
      : UIColor(red: 0.86, green: 0.88, blue: 0.91, alpha: 1)
  }

  static let auxiliary = UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(white: 1.0, alpha: 0.14)
      : UIColor(red: 0.68, green: 0.70, blue: 0.74, alpha: 0.72)
  }

  static let auxiliaryHighlighted = UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(white: 1.0, alpha: 0.30) : .white
  }

  static let keyShadow = UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor.black.withAlphaComponent(0.35)
      : UIColor.black.withAlphaComponent(0.28)
  }

  static let calloutSurface = UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(red: 0.28, green: 0.29, blue: 0.31, alpha: 1) : .white
  }

  static let accent = UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(red: 0.28, green: 0.56, blue: 1.0, alpha: 1)
      : UIColor(red: 0.04, green: 0.40, blue: 0.96, alpha: 1)
  }

  static let micSurface = UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(red: 0.22, green: 0.34, blue: 0.55, alpha: 0.65)
      : UIColor(red: 0.90, green: 0.94, blue: 1.0, alpha: 1)
  }

  static let micRecording = UIColor.systemRed

  static let micDivider = UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor.white.withAlphaComponent(0.16)
      : UIColor.black.withAlphaComponent(0.10)
  }
}

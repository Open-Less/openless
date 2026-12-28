// Appearance shared by the host preview and the keyboard extension.
import CoreGraphics
import Foundation
import OpenLessShared
import SwiftUI
import UIKit
import os

// MARK: - OS Version & Extension-Safe Device Context

nonisolated struct DictusOSVersion: Sendable {
  static var current: OperatingSystemVersion { ProcessInfo.processInfo.operatingSystemVersion }
  static var majorVersion: Int { current.majorVersion }
  static var isIOS26OrNewer: Bool { majorVersion >= 26 }
}

// MARK: - KeyboardThemeColors & DictusTheme (iOS 26 Liquid Glass + Legacy Palettes)

extension UIColor {
  convenience init(r: CGFloat, g: CGFloat, b: CGFloat, a: CGFloat = 1.0) {
    self.init(red: r / 255.0, green: g / 255.0, blue: b / 255.0, alpha: a)
  }

  convenience init(hexRGB: UInt32, alpha: CGFloat = 1.0) {
    let r = CGFloat((hexRGB >> 16) & 0xFF) / 255.0
    let g = CGFloat((hexRGB >> 8) & 0xFF) / 255.0
    let b = CGFloat(hexRGB & 0xFF) / 255.0
    self.init(red: r, green: g, blue: b, alpha: alpha)
  }
}

extension Color {
  init(hexRGB: UInt32, opacity: Double = 1.0) {
    let r = Double((hexRGB >> 16) & 0xFF) / 255.0
    let g = Double((hexRGB >> 8) & 0xFF) / 255.0
    let b = Double(hexRGB & 0xFF) / 255.0
    self.init(.sRGB, red: r, green: g, blue: b, opacity: opacity)
  }
}

struct KeyboardThemeColors: Equatable, Sendable {
  private static let accentLock = OSAllocatedUnfairLock<AppAccentColor>(initialState: .blue)

  static var currentAccent: AppAccentColor {
    accentLock.withLock { $0 }
  }

  static func setAccentColor(_ accent: AppAccentColor) {
    accentLock.withLock { $0 = accent }
  }

  private static func accentPalette(for accent: AppAccentColor) -> (primary: UInt32, highlight: UInt32, end: UInt32) {
    switch accent {
    case .blue: return (0x3D7EFF, 0x6BA3FF, 0x2563EB)
    case .indigo: return (0x5856D6, 0x818CF8, 0x4338CA)
    case .teal: return (0x14B8A6, 0x2DD4BF, 0x0F766E)
    case .green: return (0x22C55E, 0x4ADE80, 0x15803D)
    case .orange: return (0xF97316, 0xFB923C, 0xC2410C)
    case .pink: return (0xEC4899, 0xF472B6, 0xBE185D)
    case .graphite: return (0x64748B, 0x94A3B8, 0x334155)
    }
  }

  // Dictus semantic voice colors (dynamically synchronized with AppAccentColor)
  static var voicePrimaryHex: UInt32 { accentPalette(for: currentAccent).primary }
  static var voiceHighlightHex: UInt32 { accentPalette(for: currentAccent).highlight }
  static var voiceGradientEndHex: UInt32 { accentPalette(for: currentAccent).end }
  static let recordingRedHex: UInt32 = 0xEF4444
  static let confirmGreenHex: UInt32 = 0x22C55E

  static var voicePrimaryUIColor: UIColor { UIColor(hexRGB: voicePrimaryHex) }
  static var voiceHighlightUIColor: UIColor { UIColor(hexRGB: voiceHighlightHex) }
  static var voiceGradientEndUIColor: UIColor { UIColor(hexRGB: voiceGradientEndHex) }
  static let recordingRedUIColor = UIColor(hexRGB: recordingRedHex)
  static let confirmGreenUIColor = UIColor(hexRGB: confirmGreenHex)

  static var voicePrimaryColor: Color { Color(hexRGB: voicePrimaryHex) }
  static var voiceHighlightColor: Color { Color(hexRGB: voiceHighlightHex) }
  static var voiceGradientEndColor: Color { Color(hexRGB: voiceGradientEndHex) }
  static let recordingRedColor = Color(hexRGB: recordingRedHex)
  static let confirmGreenColor = Color(hexRGB: confirmGreenHex)

  static var voiceCapsuleGradient: LinearGradient {
    LinearGradient(
      colors: [voiceHighlightColor, voiceGradientEndColor],
      startPoint: .topLeading,
      endPoint: .bottomTrailing
    )
  }

  let isDark: Bool
  let regularKey: UIColor
  let specialKey: UIColor
  let popup: UIColor
  let pressedKey: UIColor
  let longPressActive: UIColor
  let text: UIColor
  let inactiveText: UIColor
  let keyShadow: UIColor
  let popupBorder: UIColor
  let shiftActive: UIColor
  let shiftTint: UIColor
  let surfaceBackground: UIColor

  static func resolved(isDark: Bool, isIOS26OrNewer: Bool = DictusOSVersion.isIOS26OrNewer) -> KeyboardThemeColors {
    let accent = voicePrimaryUIColor
    if isDark {
      let regular = isIOS26OrNewer ? UIColor(r: 61, g: 61, b: 61) : UIColor.lightGray.withAlphaComponent(0.4)
      let special = isIOS26OrNewer ? regular : UIColor.gray.withAlphaComponent(0.3)
      return KeyboardThemeColors(
        isDark: true,
        regularKey: regular,
        specialKey: special,
        popup: isIOS26OrNewer ? UIColor(r: 83, g: 83, b: 83) : UIColor(r: 109, g: 109, b: 109),
        pressedKey: isIOS26OrNewer ? UIColor(r: 38, g: 38, b: 38) : accent,
        longPressActive: accent,
        text: .white,
        inactiveText: .lightGray,
        keyShadow: isIOS26OrNewer ? .clear : UIColor(r: 103, g: 106, b: 110, a: 0.5),
        popupBorder: .clear,
        shiftActive: special,
        shiftTint: .white,
        surfaceBackground: isIOS26OrNewer ? UIColor(r: 28, g: 28, b: 30) : UIColor(r: 43, g: 43, b: 45)
      )
    } else {
      return KeyboardThemeColors(
        isDark: false,
        regularKey: .white,
        specialKey: isIOS26OrNewer ? .white : UIColor(r: 171, g: 177, b: 186),
        popup: .white,
        pressedKey: isIOS26OrNewer ? UIColor(r: 231, g: 232, b: 236) : accent,
        longPressActive: accent,
        text: .black,
        inactiveText: UIColor(white: 0.0, alpha: 0.3),
        keyShadow: isIOS26OrNewer ? .clear : UIColor(r: 136, g: 138, b: 141),
        popupBorder: isIOS26OrNewer ? .clear : UIColor(hue: 0.595, saturation: 0.04, brightness: 0.65, alpha: 1.0),
        shiftActive: .white,
        shiftTint: .black,
        surfaceBackground: isIOS26OrNewer ? UIColor(r: 232, g: 234, b: 238) : UIColor(r: 209, g: 212, b: 217)
      )
    }
  }
}

@MainActor
struct DictusTheme: Equatable {
  let colors: KeyboardThemeColors
  let appearance: UIKeyboardAppearance
  static var keyRadius: CGFloat { DictusOSVersion.isIOS26OrNewer ? 10 : 5 }
  let keyCornerRadius: CGFloat
  let popupCornerRadius: CGFloat
  let keyVerticalMargin: CGFloat
  let keyHorizontalMargin: CGFloat
  let lowerKeyFont: UIFont
  let capitalKeyFont: UIFont
  let modifierKeyFontSize: CGFloat
  let popupLowerKeyFont: UIFont
  let popupCapitalKeyFont: UIFont
  let sfSymbolConfiguration: UIImage.SymbolConfiguration

  static func current(for traits: UITraitCollection) -> DictusTheme {
    let compact = traits.verticalSizeClass == .compact
    let isDark = traits.userInterfaceStyle == .dark
    let isIOS26 = DictusOSVersion.isIOS26OrNewer
    let colors = KeyboardThemeColors.resolved(isDark: isDark, isIOS26OrNewer: isIOS26)
    let lowerFont = isIOS26 ? UIFont.systemFont(ofSize: 25.0) : UIFont.systemFont(ofSize: 25.0, weight: .light)
    let capitalFont = UIFont.systemFont(ofSize: 22.0)
    let popupDelta: CGFloat = isDark ? 10.0 : 16.0
    return DictusTheme(
      colors: colors,
      appearance: isDark ? .dark : .light,
      keyCornerRadius: keyRadius,
      popupCornerRadius: KeyPlaneGeometry.popupCornerRadius,
      keyVerticalMargin: compact ? 3.5 : (isIOS26 ? 5.5 : 6.0),
      keyHorizontalMargin: KeyPlaneGeometry.keyGap / 2,
      lowerKeyFont: lowerFont,
      capitalKeyFont: capitalFont,
      modifierKeyFontSize: 16.0,
      popupLowerKeyFont: lowerFont.withSize(lowerFont.pointSize + popupDelta),
      popupCapitalKeyFont: capitalFont.withSize(capitalFont.pointSize + popupDelta),
      sfSymbolConfiguration: UIImage.SymbolConfiguration(pointSize: compact ? 19 : 20, weight: .regular)
    )
  }
}

// MARK: - iOS 26 Liquid Glass Helpers (SwiftUI — Extension-Safe, iOS 16–25 Material Fallback)

struct DictusGlassGroup<Content: View>: View {
  let spacing: CGFloat
  @ViewBuilder let content: () -> Content

  init(spacing: CGFloat = 8, @ViewBuilder content: @escaping () -> Content) {
    self.spacing = spacing
    self.content = content
  }

  var body: some View {
    if #available(iOS 26.0, *) {
      GlassEffectContainer(spacing: spacing) {
        content()
      }
    } else {
      content()
    }
  }
}

struct DictusGlassCapsuleModifier: ViewModifier {
  let tint: Color?
  let interactive: Bool
  @Environment(\.colorScheme) private var colorScheme

  init(tint: Color? = nil, interactive: Bool = true) {
    self.tint = tint
    self.interactive = interactive
  }

  func body(content: Content) -> some View {
    if #available(iOS 26.0, *) {
      if let tint {
        let softTint = tint.opacity(colorScheme == .dark ? 0.28 : 0.16)
        if interactive {
          content.glassEffect(.regular.tint(softTint).interactive(), in: Capsule())
        } else {
          content.glassEffect(.regular.tint(softTint), in: Capsule())
        }
      } else {
        if interactive {
          content.glassEffect(.regular.interactive(), in: Capsule())
        } else {
          content.glassEffect(.regular, in: Capsule())
        }
      }
    } else {
      content
        .background {
          ZStack {
            Capsule().fill(.regularMaterial)
            if let tint {
              Capsule().fill(tint.opacity(colorScheme == .dark ? 0.26 : 0.16))
            } else {
              Capsule().fill(
                colorScheme == .dark
                  ? Color(white: 0.16).opacity(0.52)
                  : Color.white.opacity(0.48)
              )
            }
          }
        }
        .overlay {
          Capsule().strokeBorder(
            LinearGradient(
              colors: colorScheme == .dark
                ? [Color.white.opacity(0.24), Color.white.opacity(0.08)]
                : [Color.white.opacity(0.88), Color.white.opacity(0.40)],
              startPoint: .top,
              endPoint: .bottom
            ),
            lineWidth: 0.65
          )
        }
    }
  }
}

struct DictusGlassProminentCapsuleModifier: ViewModifier {
  let tint: Color
  let interactive: Bool
  @Environment(\.colorScheme) private var colorScheme

  init(tint: Color, interactive: Bool = true) {
    self.tint = tint
    self.interactive = interactive
  }

  func body(content: Content) -> some View {
    let labeled = content.foregroundStyle(.white)
    if #available(iOS 26.0, *) {
      let backed = labeled.background {
        Capsule().fill(tint.opacity(colorScheme == .dark ? 0.36 : 0.44))
      }
      if interactive {
        backed.glassEffect(.regular.tint(tint).interactive(), in: Capsule())
      } else {
        backed.glassEffect(.regular.tint(tint), in: Capsule())
      }
    } else {
      labeled
        .background {
          ZStack {
            Capsule().fill(.regularMaterial)
            Capsule().fill(tint.opacity(0.86))
          }
        }
        .overlay {
          Capsule().strokeBorder(
            LinearGradient(
              colors: [
                Color.white.opacity(colorScheme == .dark ? 0.34 : 0.56),
                Color.white.opacity(0.08),
              ],
              startPoint: .top,
              endPoint: .bottom
            ),
            lineWidth: 0.7
          )
        }
    }
  }
}

struct DictusGlassPanelModifier: ViewModifier {
  let cornerRadius: CGFloat
  let interactive: Bool
  let tint: Color?
  @Environment(\.colorScheme) private var colorScheme

  init(cornerRadius: CGFloat = 20, interactive: Bool = false, tint: Color? = nil) {
    self.cornerRadius = cornerRadius
    self.interactive = interactive
    self.tint = tint
  }

  func body(content: Content) -> some View {
    let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
    if #available(iOS 26.0, *) {
      if let tint {
        let softTint = tint.opacity(colorScheme == .dark ? 0.28 : 0.16)
        if interactive {
          content.glassEffect(.regular.tint(softTint).interactive(), in: shape)
        } else {
          content.glassEffect(.regular.tint(softTint), in: shape)
        }
      } else {
        if interactive {
          content.glassEffect(.regular.interactive(), in: shape)
        } else {
          content.glassEffect(.regular, in: shape)
        }
      }
    } else {
      content
        .background {
          ZStack {
            shape.fill(.ultraThinMaterial)
            if let tint {
              shape.fill(tint.opacity(colorScheme == .dark ? 0.24 : 0.14))
            } else {
              shape.fill(
                colorScheme == .dark
                  ? Color(white: 0.14).opacity(0.56)
                  : Color.white.opacity(0.46)
              )
            }
          }
        }
        .overlay {
          shape.strokeBorder(
            LinearGradient(
              colors: colorScheme == .dark
                ? [Color.white.opacity(0.22), Color.white.opacity(0.06)]
                : [Color.white.opacity(0.88), Color.white.opacity(0.38)],
              startPoint: .topLeading,
              endPoint: .bottomTrailing
            ),
            lineWidth: 0.7
          )
        }
    }
  }
}

extension View {
  func dictusGlassCapsule(tint: Color? = nil, interactive: Bool = true) -> some View {
    modifier(DictusGlassCapsuleModifier(tint: tint, interactive: interactive))
  }

  func dictusGlassProminentCapsule(tint: Color, interactive: Bool = true) -> some View {
    modifier(DictusGlassProminentCapsuleModifier(tint: tint, interactive: interactive))
  }

  func dictusGlassPanel(
    cornerRadius: CGFloat = 20,
    interactive: Bool = false,
    tint: Color? = nil
  ) -> some View {
    modifier(DictusGlassPanelModifier(cornerRadius: cornerRadius, interactive: interactive, tint: tint))
  }
}

/// Crisp, zero-layout-shift flat press feedback for keyboard toolbar and clipboard buttons.
/// Honors Reduce Motion and leaves button bounds, padding, and candidate geometry untouched.
struct DictusFlatPressButtonStyle: ButtonStyle {
  var pressedScale: CGFloat = 0.95
  var pressedOpacity: Double = 0.72
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .opacity(configuration.isPressed ? pressedOpacity : 1.0)
      .scaleEffect(configuration.isPressed && !reduceMotion ? pressedScale : 1.0)
      .animation(
        reduceMotion
          ? .easeOut(duration: 0.10)
          : .easeOut(duration: configuration.isPressed ? 0.05 : 0.14),
        value: configuration.isPressed
      )
  }
}

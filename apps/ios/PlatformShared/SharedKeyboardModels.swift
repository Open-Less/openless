// Single authoritative source of truth for Dictus iOS 26 keyboard geometry, color palettes,
// 4-page Chinese/English layouts, dynamic Row-4 allocation, and long-press variants.
// Consumed identically by `OpenLessKeyboard` and the Settings 1:1 preview card.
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

@MainActor
struct DictusDeviceContext: Equatable {
  let screenSize: CGSize
  let isPad: Bool
  let isLandscape: Bool

  static var current: DictusDeviceContext {
    let bounds = UIScreen.main.bounds.size
    let idiom = UIDevice.current.userInterfaceIdiom
    return DictusDeviceContext(
      screenSize: bounds,
      isPad: idiom == .pad,
      isLandscape: bounds.width > bounds.height
    )
  }

  var isPhone: Bool { !isPad }
  var longerSide: CGFloat { max(screenSize.width, screenSize.height) }
  var isLargeIPad: Bool { isPad && longerSide >= 1300 }

  /// Face ID iPhones & modern iPads where iOS renders its own globe below the keyboard.
  var hasSensorHousing: Bool {
    if isPad { return true }
    return longerSide >= 812
  }

  func shouldUseIPadLayout(traitCollection: UITraitCollection) -> Bool {
    guard isPad else { return false }
    return traitCollection.horizontalSizeClass != .compact
  }

  func isIPhoneAppRunningOnIPad(traitCollection: UITraitCollection) -> Bool {
    UIDevice.current.model.lowercased().contains("ipad")
      && !shouldUseIPadLayout(traitCollection: traitCollection)
  }
}

nonisolated enum KeyPlaneSizeClass: String, CaseIterable, Sendable {
  case small
  case standard
  case large

  static func forScreen(_ size: CGSize) -> KeyPlaneSizeClass {
    let tall = max(size.width, size.height)
    if tall < 700 { return .small }
    return tall < 900 ? .standard : .large
  }
}

// MARK: - KeyPlaneGeometry (Dictus iOS 26 Measured Constants, KEYBOARD.md §2.2)

nonisolated struct KeyPlaneGeometry: Equatable, Sendable {
  static let toolbarHeight: CGFloat = 52
  static let keyGap: CGFloat = 6
  static let popupCornerRadius: CGFloat = 12

  let sizeClass: KeyPlaneSizeClass
  let isPad: Bool
  let isLandscape: Bool
  let keyHeight: CGFloat
  let rowPitch: CGFloat
  let bottomInset: CGFloat
  let sideInset: CGFloat
  let baseKeyPlaneHeight: CGFloat
  let keyCornerRadius: CGFloat

  var keyVerticalMargin: CGFloat {
    max(2, (rowPitch - keyHeight) / 2)
  }

  var keyHorizontalMargin: CGFloat {
    Self.keyGap / 2
  }

  func scaledKeyPlaneHeight(scale: KeyboardHeightScale) -> CGFloat {
    scaledKeyPlaneHeight(factor: scale.factor)
  }

  func scaledKeyPlaneHeight(factor: Double) -> CGFloat {
    let valid = CGFloat(KeyboardSizing.validScale(factor))
    return (baseKeyPlaneHeight * valid).rounded()
  }

  func totalKeyboardHeight(scale: KeyboardHeightScale) -> CGFloat {
    Self.toolbarHeight + scaledKeyPlaneHeight(scale: scale)
  }

  static func resolved(
    screenSize: CGSize,
    isPad: Bool,
    isLandscape: Bool,
    isIPhoneOnIPad: Bool = false,
    isLargeIPad: Bool = false,
    isIOS26OrNewer: Bool = DictusOSVersion.isIOS26OrNewer
  ) -> KeyPlaneGeometry {
    let sizeClass = KeyPlaneSizeClass.forScreen(screenSize)
    let cornerRadius: CGFloat = isIOS26OrNewer ? 10.0 : 5.0

    if isIPhoneOnIPad {
      let portrait: CGFloat = isLargeIPad ? 328 : 258
      let total = isLandscape ? (portrait - 56) : portrait
      let pitch = (total / 4).rounded(.down)
      return KeyPlaneGeometry(
        sizeClass: sizeClass,
        isPad: false,
        isLandscape: isLandscape,
        keyHeight: pitch - 10,
        rowPitch: pitch,
        bottomInset: 4,
        sideInset: 6.5,
        baseKeyPlaneHeight: total,
        keyCornerRadius: cornerRadius
      )
    }

    if isPad {
      let total: CGFloat = isLandscape ? 398 : 318
      let pitch = (total / 4).rounded(.down)
      return KeyPlaneGeometry(
        sizeClass: sizeClass,
        isPad: true,
        isLandscape: isLandscape,
        keyHeight: pitch - 12,
        rowPitch: pitch,
        bottomInset: 6,
        sideInset: 6.5,
        baseKeyPlaneHeight: total,
        keyCornerRadius: cornerRadius
      )
    }

    if isLandscape {
      let total: CGFloat = sizeClass == .small ? 170 : 175
      let sideInset: CGFloat = sizeClass == .small ? 72 : 4
      let pitch: CGFloat = sizeClass == .small ? 42 : 43
      return KeyPlaneGeometry(
        sizeClass: sizeClass,
        isPad: false,
        isLandscape: true,
        keyHeight: pitch - 7,
        rowPitch: pitch,
        bottomInset: total - pitch * 4,
        sideInset: sideInset,
        baseKeyPlaneHeight: total,
        keyCornerRadius: cornerRadius
      )
    }

    // Portrait iPhone — exact Dictus iOS 26 measured specs
    switch sizeClass {
    case .small:
      return KeyPlaneGeometry(
        sizeClass: .small,
        isPad: false,
        isLandscape: false,
        keyHeight: 42,
        rowPitch: 54,
        bottomInset: 4,
        sideInset: 6.5,
        baseKeyPlaneHeight: 216,
        keyCornerRadius: cornerRadius
      )
    case .standard:
      return KeyPlaneGeometry(
        sizeClass: .standard,
        isPad: false,
        isLandscape: false,
        keyHeight: 43,
        rowPitch: 54,
        bottomInset: 3,
        sideInset: 6.5,
        baseKeyPlaneHeight: 216,
        keyCornerRadius: cornerRadius
      )
    case .large:
      return KeyPlaneGeometry(
        sizeClass: .large,
        isPad: false,
        isLandscape: false,
        keyHeight: 45,
        rowPitch: 56,
        bottomInset: 5.5,
        sideInset: 6.5,
        baseKeyPlaneHeight: 224,
        keyCornerRadius: cornerRadius
      )
    }
  }

  @MainActor
  static func current(
    for context: DictusDeviceContext = .current,
    traitCollection: UITraitCollection = UIScreen.main.traitCollection,
    overrideIsLandscape: Bool? = nil
  ) -> KeyPlaneGeometry {
    resolved(
      screenSize: context.screenSize,
      isPad: context.shouldUseIPadLayout(traitCollection: traitCollection),
      isLandscape: overrideIsLandscape ?? context.isLandscape,
      isIPhoneOnIPad: context.isIPhoneAppRunningOnIPad(traitCollection: traitCollection),
      isLargeIPad: context.isLargeIPad
    )
  }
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
    let device = DictusDeviceContext.current
    let isDark = traits.userInterfaceStyle == .dark
    let isIOS26 = DictusOSVersion.isIOS26OrNewer
    let colors = KeyboardThemeColors.resolved(isDark: isDark, isIOS26OrNewer: isIOS26)
    let lowerFont = isIOS26 ? UIFont.systemFont(ofSize: 25.0) : UIFont.systemFont(ofSize: 25.0, weight: .light)
    let capitalFont = UIFont.systemFont(ofSize: 22.0)
    let popupDelta: CGFloat = isDark ? 10.0 : 16.0
    return DictusTheme(
      colors: colors,
      appearance: isDark ? .dark : .light,
      keyCornerRadius: isIOS26 ? 10.0 : 5.0,
      popupCornerRadius: KeyPlaneGeometry.popupCornerRadius,
      keyVerticalMargin: device.isLandscape ? 3.5 : (isIOS26 ? 5.5 : 6.0),
      keyHorizontalMargin: KeyPlaneGeometry.keyGap / 2,
      lowerKeyFont: lowerFont,
      capitalKeyFont: capitalFont,
      modifierKeyFontSize: 16.0,
      popupLowerKeyFont: lowerFont.withSize(lowerFont.pointSize + popupDelta),
      popupCapitalKeyFont: capitalFont.withSize(capitalFont.pointSize + popupDelta),
      sfSymbolConfiguration: UIImage.SymbolConfiguration(pointSize: device.isLandscape ? 19 : 20, weight: .regular)
    )
  }
}

// MARK: - KeyboardPage, KeyType & KeyDefinition

nonisolated enum KeyboardPage: String, Equatable, Hashable, CaseIterable, Sendable {
  case normal
  case shifted
  case capslock
  case symbols1
  case symbols2
}

nonisolated enum KeyType: Hashable, Sendable {
  case input(key: String, alternate: String? = nil)
  case spacer
  case shift
  case backspace
  case spacebar(title: String)
  case returnKey(title: String)
  case symbols
  case shiftSymbols
  case globe
  case languageSwitch(label: String)
  case voiceMic

  var triggersOnTouchDown: Bool {
    switch self {
    case .shift, .backspace, .symbols, .shiftSymbols:
      return true
    default:
      return false
    }
  }

  var triggersOnTouchUp: Bool { !triggersOnTouchDown }
  var supportsDoubleTap: Bool { self == .shift }
  var supportsRepeatTrigger: Bool { self == .backspace }

  var isSpecialKeyStyle: Bool {
    switch self {
    case .input, .spacebar:
      return false
    default:
      return true
    }
  }

  var isInputKey: Bool {
    if case .input = self { return true }
    return false
  }
}

nonisolated struct KeyDefinition: Equatable, Hashable, Sendable {
  let type: KeyType
  let widthUnits: CGFloat

  init(type: KeyType, widthUnits: CGFloat = 1.0) {
    self.type = type
    self.widthUnits = widthUnits
  }

  func displayTitle(for page: KeyboardPage) -> String? {
    switch type {
    case .input(let text, _):
      return text
    case .spacebar(let title):
      return title
    case .returnKey(let title):
      return title
    case .languageSwitch(let label):
      return label
    case .symbols:
      return (page == .symbols1 || page == .symbols2) ? "ABC" : "123"
    case .shiftSymbols:
      return page == .symbols2 ? "123" : "#+="
    case .spacer, .shift, .backspace, .globe, .voiceMic:
      return nil
    }
  }

  func accessibilityLabel(for page: KeyboardPage, localizer: InterfaceLocalizer) -> String? {
    switch type {
    case .input(let text, _): return text
    case .spacebar: return localizer.text("空格")
    case .backspace: return localizer.text("删除")
    case .shift: return localizer.text("切换大小写")
    case .languageSwitch: return "Language"
    case .voiceMic: return localizer.text("开始说话")
    case .symbols:
      return (page == .symbols1 || page == .symbols2) ? "ABC" : "123"
    case .shiftSymbols:
      return page == .symbols2 ? "123" : "#+="
    case .globe:
      return "Next Keyboard"
    case .returnKey(let title):
      return title
    case .spacer:
      return nil
    }
  }
}

nonisolated struct KeyboardLayoutDefinition: Equatable, Sendable {
  let language: KeyboardLanguage
  let spaceTitle: String
  let returnTitle: String
  let longPressVariants: [String: [String]]
  let normal: [[KeyDefinition]]
  let shifted: [[KeyDefinition]]
  let symbols1: [[KeyDefinition]]
  let symbols2: [[KeyDefinition]]

  func rows(for page: KeyboardPage) -> [[KeyDefinition]] {
    switch page {
    case .normal: return normal
    case .shifted, .capslock: return shifted
    case .symbols1: return symbols1
    case .symbols2: return symbols2
    }
  }
}

// MARK: - 4-Page Dynamic Layout Generator (KEYBOARD.md §2.2)

nonisolated enum OpenLessKeyboardLayouts {
  static let longPressVariants: [String: [String]] = [
    "a": ["à", "á", "â", "ä", "æ", "ã", "å", "ā"],
    "e": ["è", "é", "ê", "ë", "ē", "ė", "ę"],
    "i": ["î", "ï", "í", "ī", "į", "ì"],
    "o": ["ô", "ö", "ò", "ó", "œ", "ø", "ō", "õ"],
    "u": ["û", "ü", "ù", "ú", "ū"],
    "c": ["ç", "ć", "č"],
    "n": ["ñ", "ń"],
    "s": ["ß", "ś", "š"],
    "y": ["ÿ"],
    "z": ["ž", "ź", "ż"],
    "-": ["–", "—", "•"],
    "/": ["\\"],
    "$": ["¥", "€", "£", "₩", "¢"],
    "¥": ["$", "€", "£", "₩"],
    "&": ["§"],
    "\"": ["“", "”", "«", "»", "„"],
    "'": ["‘", "’", "`"],
    "?": ["¿", "？"],
    "!": ["¡", "！"],
    ".": ["…", "。"],
    ",": ["，", "、"],
    "0": ["°"],
  ]

  private static func key(_ char: String, width: CGFloat = 1.0) -> KeyDefinition {
    KeyDefinition(type: .input(key: char), widthUnits: width)
  }

  private static func row(_ chars: String...) -> [KeyDefinition] {
    chars.map { key($0) }
  }

  /// Dynamic Row-4 builder totaling exactly `10.0` units across all 4 combinations.
  static func bottomRow(
    language: KeyboardLanguage,
    needsGlobe: Bool,
    voiceButtonPlacement: VoiceButtonPlacement,
    spaceTitle: String,
    returnTitle: String
  ) -> [KeyDefinition] {
    let langLabel = language == .chinese ? "中" : "EN"
    let includeBottomMic = voiceButtonPlacement == .bottomRow

    if includeBottomMic {
      if needsGlobe {
        return [
          KeyDefinition(type: .symbols, widthUnits: 1.15),
          KeyDefinition(type: .globe, widthUnits: 1.00),
          KeyDefinition(type: .languageSwitch(label: langLabel), widthUnits: 1.05),
          KeyDefinition(type: .spacebar(title: spaceTitle), widthUnits: 3.50),
          KeyDefinition(type: .voiceMic, widthUnits: 1.35),
          KeyDefinition(type: .returnKey(title: returnTitle), widthUnits: 1.95),
        ]
      }
      return [
        KeyDefinition(type: .symbols, widthUnits: 1.25),
        KeyDefinition(type: .languageSwitch(label: langLabel), widthUnits: 1.15),
        KeyDefinition(type: .spacebar(title: spaceTitle), widthUnits: 3.90),
        KeyDefinition(type: .voiceMic, widthUnits: 1.50),
        KeyDefinition(type: .returnKey(title: returnTitle), widthUnits: 2.20),
      ]
    }

    if needsGlobe {
      return [
        KeyDefinition(type: .symbols, widthUnits: 1.15),
        KeyDefinition(type: .globe, widthUnits: 1.05),
        KeyDefinition(type: .languageSwitch(label: langLabel), widthUnits: 1.15),
        KeyDefinition(type: .spacebar(title: spaceTitle), widthUnits: 4.45),
        KeyDefinition(type: .returnKey(title: returnTitle), widthUnits: 2.20),
      ]
    }

    return [
      KeyDefinition(type: .symbols, widthUnits: 1.25),
      KeyDefinition(type: .languageSwitch(label: langLabel), widthUnits: 1.25),
      KeyDefinition(type: .spacebar(title: spaceTitle), widthUnits: 5.00),
      KeyDefinition(type: .returnKey(title: returnTitle), widthUnits: 2.50),
    ]
  }

  static func build(
    language: KeyboardLanguage,
    needsGlobe: Bool,
    voiceButtonPlacement: VoiceButtonPlacement,
    localizer: InterfaceLocalizer = InterfaceLocalizer()
  ) -> KeyboardLayoutDefinition {
    let spaceTitle = language == .chinese ? localizer.text("空格") : "space"
    let returnTitle = language == .chinese ? localizer.text("换行") : "return"
    let row4 = bottomRow(
      language: language,
      needsGlobe: needsGlobe,
      voiceButtonPlacement: voiceButtonPlacement,
      spaceTitle: spaceTitle,
      returnTitle: returnTitle
    )

    let normal: [[KeyDefinition]] = [
      row("q", "w", "e", "r", "t", "y", "u", "i", "o", "p"),
      [KeyDefinition(type: .spacer, widthUnits: 0.5)]
        + row("a", "s", "d", "f", "g", "h", "j", "k", "l")
        + [KeyDefinition(type: .spacer, widthUnits: 0.5)],
      [KeyDefinition(type: .shift, widthUnits: 1.5)]
        + row("z", "x", "c", "v", "b", "n", "m")
        + [KeyDefinition(type: .backspace, widthUnits: 1.5)],
      row4,
    ]

    let shifted: [[KeyDefinition]] = [
      row("Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P"),
      [KeyDefinition(type: .spacer, widthUnits: 0.5)]
        + row("A", "S", "D", "F", "G", "H", "J", "K", "L")
        + [KeyDefinition(type: .spacer, widthUnits: 0.5)],
      [KeyDefinition(type: .shift, widthUnits: 1.5)]
        + row("Z", "X", "C", "V", "B", "N", "M")
        + [KeyDefinition(type: .backspace, widthUnits: 1.5)],
      row4,
    ]

    let symbols1Row2: [KeyDefinition] = language == .chinese
      ? row("-", "/", "：", "；", "（", "）", "¥", "@", "“", "”")
      : row("-", "/", ":", ";", "(", ")", "$", "&", "@", "\"")
    let symbols1Row3Mid: [KeyDefinition] = language == .chinese
      ? [key("。", width: 1.4), key("，", width: 1.4), key("、", width: 1.4), key("？", width: 1.4), key("！", width: 1.4)]
      : [key(".", width: 1.4), key(",", width: 1.4), key("?", width: 1.4), key("!", width: 1.4), key("'", width: 1.4)]

    let symbols1: [[KeyDefinition]] = [
      row("1", "2", "3", "4", "5", "6", "7", "8", "9", "0"),
      symbols1Row2,
      [KeyDefinition(type: .shiftSymbols, widthUnits: 1.5)]
        + symbols1Row3Mid
        + [KeyDefinition(type: .backspace, widthUnits: 1.5)],
      row4,
    ]

    let symbols2: [[KeyDefinition]] = [
      language == .chinese
        ? row("【", "】", "{", "}", "#", "%", "^", "*", "+", "=")
        : row("[", "]", "{", "}", "#", "%", "^", "*", "+", "="),
      language == .chinese
        ? row("_", "—", "\\", "|", "~", "《", "》", "€", "£", "·")
        : row("_", "\\", "|", "~", "<", ">", "€", "£", "¥", "•"),
      [KeyDefinition(type: .shiftSymbols, widthUnits: 1.5)]
        + [key(".", width: 1.4), key(",", width: 1.4), key("?", width: 1.4), key("!", width: 1.4), key("'", width: 1.4)]
        + [KeyDefinition(type: .backspace, widthUnits: 1.5)],
      row4,
    ]

    return KeyboardLayoutDefinition(
      language: language,
      spaceTitle: spaceTitle,
      returnTitle: returnTitle,
      longPressVariants: longPressVariants,
      normal: normal,
      shifted: shifted,
      symbols1: symbols1,
      symbols2: symbols2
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

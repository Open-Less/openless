// Shared keyboard layout, theme, and sizing definitions consumed directly by
// both `OpenLessKeyboard` and the `OpenLess` host app (`KeyboardSettingsView`
// preview + `HomeView` hero artwork), guaranteeing a single source of truth.
import CoreGraphics
import Foundation
import OpenLessShared
import UIKit

// MARK: - iOS Version & Device Context (Extension-Safe)

nonisolated struct DictusOSVersion {
  static var current: OperatingSystemVersion { ProcessInfo.processInfo.operatingSystemVersion }
  static var majorVersion: Int { current.majorVersion }
  static var isIOS26OrNewer: Bool { majorVersion >= 26 }
}

@MainActor
struct DictusDeviceContext {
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
  var isLargeLandscape: Bool { isLargeIPad && isLandscape }
  var isSmallOrMediumLandscape: Bool { isPad && !isLargeIPad && isLandscape }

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
    UIDevice.current.model.lowercased().contains("ipad") && !shouldUseIPadLayout(traitCollection: traitCollection)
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

extension UIColor {
  convenience init(r: CGFloat, g: CGFloat, b: CGFloat, a: CGFloat = 1.0) {
    self.init(red: r / 255.0, green: g / 255.0, blue: b / 255.0, alpha: a)
  }
}

// MARK: - KeyType & KeyDefinition

nonisolated enum DictusKeyType: Hashable, Sendable {
  case input(key: String, alternate: String?)
  case spacer
  case shift
  case backspace
  case spacebar(name: String)
  case returnkey(name: String)
  case symbols
  case shiftSymbols
  case keyboard
  case languageSwitch(label: String)
  case voiceMic

  var supportsDoubleTap: Bool { self == .shift }

  var triggersOnTouchDown: Bool {
    switch self {
    case .shift, .backspace, .symbols, .shiftSymbols: true
    default: false
    }
  }

  var triggersOnTouchUp: Bool { !triggersOnTouchDown }
  var supportsRepeatTrigger: Bool { self == .backspace }

  var isSpecialKeyStyle: Bool {
    switch self {
    case .input, .spacebar: false
    default: true
    }
  }

  var isInputKey: Bool {
    if case .input = self { return true }
    return false
  }

  var isDigit: Bool {
    guard case .input(let character, _) = self else { return false }
    return character.count == 1 && "1234567890".contains(character)
  }
}

nonisolated struct DictusKeyDefinition: Sendable {
  let type: DictusKeyType
  let size: CGSize

  init(type: DictusKeyType, size: CGSize = CGSize(width: 1, height: 1)) {
    self.type = type
    self.size = size
  }

  func accessibilityLabel(for page: DictusKeyboardPage, localizer: InterfaceLocalizer) -> String? {
    switch type {
    case .input(let text, _): return text
    case .spacebar: return localizer.text("空格")
    case .backspace: return localizer.text("删除")
    case .shift: return localizer.text("切换大小写")
    case .languageSwitch: return localizer.text("切换语言")
    case .voiceMic: return localizer.text("语音输入")
    case .symbols:
      switch page {
      case .symbols1, .symbols2: return "ABC"
      default: return "123"
      }
    case .shiftSymbols:
      return page == .symbols2 ? "123" : "#+="
    default:
      return nil
    }
  }
}

nonisolated enum DictusKeyboardPage: Equatable, Sendable {
  case normal
  case shifted
  case capslock
  case symbols1
  case symbols2
}

nonisolated struct DictusKeyboardDefinition: Sendable {
  struct Layout: Sendable {
    var normal: [[DictusKeyDefinition]]
    var shifted: [[DictusKeyDefinition]]
    var symbols1: [[DictusKeyDefinition]]
    var symbols2: [[DictusKeyDefinition]]
  }

  let name: String
  let spaceName: String
  let returnName: String
  let longPress: [String: [String]]
  let layout: Layout
}

// MARK: - OpenLess Keyboard Layouts

enum OpenLessKeyboardLayouts {
  private static func key(_ char: String, width: CGFloat = 1) -> DictusKeyDefinition {
    DictusKeyDefinition(type: .input(key: char, alternate: nil), size: CGSize(width: width, height: 1))
  }

  private static func inputRow(_ chars: String...) -> [DictusKeyDefinition] {
    chars.map { key($0) }
  }

  private static let longPressMap: [String: [String]] = [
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

  private static func bottomRow(
    language: KeyboardLanguage,
    needsGlobe: Bool,
    voiceButtonPlacement: VoiceButtonPlacement,
    spaceName: String,
    returnName: String
  ) -> [DictusKeyDefinition] {
    let langLabel = language == .chinese ? "中" : "EN"
    let includeBottomMic = voiceButtonPlacement == .bottomRight

    if includeBottomMic {
      if needsGlobe {
        return [
          DictusKeyDefinition(type: .symbols, size: CGSize(width: 1.15, height: 1)),
          DictusKeyDefinition(type: .keyboard, size: CGSize(width: 1.0, height: 1)),
          DictusKeyDefinition(type: .languageSwitch(label: langLabel), size: CGSize(width: 1.05, height: 1)),
          DictusKeyDefinition(type: .spacebar(name: spaceName), size: CGSize(width: 3.5, height: 1)),
          DictusKeyDefinition(type: .voiceMic, size: CGSize(width: 1.35, height: 1)),
          DictusKeyDefinition(type: .returnkey(name: returnName), size: CGSize(width: 1.95, height: 1)),
        ]
      }
      return [
        DictusKeyDefinition(type: .symbols, size: CGSize(width: 1.25, height: 1)),
        DictusKeyDefinition(type: .languageSwitch(label: langLabel), size: CGSize(width: 1.15, height: 1)),
        DictusKeyDefinition(type: .spacebar(name: spaceName), size: CGSize(width: 3.9, height: 1)),
        DictusKeyDefinition(type: .voiceMic, size: CGSize(width: 1.5, height: 1)),
        DictusKeyDefinition(type: .returnkey(name: returnName), size: CGSize(width: 2.2, height: 1)),
      ]
    }

    if needsGlobe {
      return [
        DictusKeyDefinition(type: .symbols, size: CGSize(width: 1.15, height: 1)),
        DictusKeyDefinition(type: .keyboard, size: CGSize(width: 1.05, height: 1)),
        DictusKeyDefinition(type: .languageSwitch(label: langLabel), size: CGSize(width: 1.15, height: 1)),
        DictusKeyDefinition(type: .spacebar(name: spaceName), size: CGSize(width: 4.45, height: 1)),
        DictusKeyDefinition(type: .returnkey(name: returnName), size: CGSize(width: 2.2, height: 1)),
      ]
    }
    return [
      DictusKeyDefinition(type: .symbols, size: CGSize(width: 1.25, height: 1)),
      DictusKeyDefinition(type: .languageSwitch(label: langLabel), size: CGSize(width: 1.25, height: 1)),
      DictusKeyDefinition(type: .spacebar(name: spaceName), size: CGSize(width: 5.0, height: 1)),
      DictusKeyDefinition(type: .returnkey(name: returnName), size: CGSize(width: 2.5, height: 1)),
    ]
  }

  static func build(
    language: KeyboardLanguage,
    needsGlobe: Bool,
    voiceButtonPlacement: VoiceButtonPlacement,
    localizer: InterfaceLocalizer
  ) -> DictusKeyboardDefinition {
    let spaceName = language == .chinese ? localizer.text("空格") : "space"
    let returnName = language == .chinese ? localizer.text("换行") : "return"
    let row4 = bottomRow(
      language: language,
      needsGlobe: needsGlobe,
      voiceButtonPlacement: voiceButtonPlacement,
      spaceName: spaceName,
      returnName: returnName
    )

    let normal: [[DictusKeyDefinition]] = [
      inputRow("q", "w", "e", "r", "t", "y", "u", "i", "o", "p"),
      [
        DictusKeyDefinition(type: .spacer, size: CGSize(width: 0.5, height: 1)),
        key("a"), key("s"), key("d"), key("f"), key("g"), key("h"), key("j"), key("k"), key("l"),
        DictusKeyDefinition(type: .spacer, size: CGSize(width: 0.5, height: 1)),
      ],
      [
        DictusKeyDefinition(type: .shift, size: CGSize(width: 1.5, height: 1)),
        key("z"), key("x"), key("c"), key("v"), key("b"), key("n"), key("m"),
        DictusKeyDefinition(type: .backspace, size: CGSize(width: 1.5, height: 1)),
      ],
      row4,
    ]

    let shifted: [[DictusKeyDefinition]] = [
      inputRow("Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P"),
      [
        DictusKeyDefinition(type: .spacer, size: CGSize(width: 0.5, height: 1)),
        key("A"), key("S"), key("D"), key("F"), key("G"), key("H"), key("J"), key("K"), key("L"),
        DictusKeyDefinition(type: .spacer, size: CGSize(width: 0.5, height: 1)),
      ],
      [
        DictusKeyDefinition(type: .shift, size: CGSize(width: 1.5, height: 1)),
        key("Z"), key("X"), key("C"), key("V"), key("B"), key("N"), key("M"),
        DictusKeyDefinition(type: .backspace, size: CGSize(width: 1.5, height: 1)),
      ],
      row4,
    ]

    let numbersRow2: [DictusKeyDefinition] = language == .chinese
      ? inputRow("-", "/", "：", "；", "（", "）", "¥", "@", "“", "”")
      : inputRow("-", "/", ":", ";", "(", ")", "$", "&", "@", "\"")
    let numbersRow3Mid: [DictusKeyDefinition] = language == .chinese
      ? [key("。", width: 1.4), key("，", width: 1.4), key("、", width: 1.4), key("？", width: 1.4), key("！", width: 1.4)]
      : [key(".", width: 1.4), key(",", width: 1.4), key("?", width: 1.4), key("!", width: 1.4), key("'", width: 1.4)]

    let symbols1: [[DictusKeyDefinition]] = [
      inputRow("1", "2", "3", "4", "5", "6", "7", "8", "9", "0"),
      numbersRow2,
      [DictusKeyDefinition(type: .shiftSymbols, size: CGSize(width: 1.5, height: 1))]
        + numbersRow3Mid
        + [DictusKeyDefinition(type: .backspace, size: CGSize(width: 1.5, height: 1))],
      row4,
    ]

    let symbols2: [[DictusKeyDefinition]] = [
      language == .chinese
        ? inputRow("【", "】", "{", "}", "#", "%", "^", "*", "+", "=")
        : inputRow("[", "]", "{", "}", "#", "%", "^", "*", "+", "="),
      language == .chinese
        ? inputRow("_", "—", "\\", "|", "~", "《", "》", "€", "£", "·")
        : inputRow("_", "\\", "|", "~", "<", ">", "€", "£", "¥", "•"),
      [DictusKeyDefinition(type: .shiftSymbols, size: CGSize(width: 1.5, height: 1))]
        + [key(".", width: 1.4), key(",", width: 1.4), key("?", width: 1.4), key("!", width: 1.4), key("'", width: 1.4)]
        + [DictusKeyDefinition(type: .backspace, size: CGSize(width: 1.5, height: 1))],
      row4,
    ]

    return DictusKeyboardDefinition(
      name: language == .chinese ? "Chinese QWERTY" : "English QWERTY",
      spaceName: spaceName,
      returnName: returnName,
      longPress: longPressMap,
      layout: .init(normal: normal, shifted: shifted, symbols1: symbols1, symbols2: symbols2)
    )
  }
}

// MARK: - DictusTheme (Shared iOS 26 + Legacy Light/Dark palette & metrics)

@MainActor
struct DictusTheme {
  let appearance: UIKeyboardAppearance
  let regularKeyColor: UIColor
  let specialKeyColor: UIColor
  let popupColor: UIColor
  let backgroundColor: UIColor
  let textColor: UIColor
  let inactiveTextColor: UIColor
  let borderColor: UIColor
  let specialKeyBorderColor: UIColor
  let keyShadowColor: UIColor
  let shiftActiveColor: UIColor
  let shiftTintColor: UIColor
  let popupBorderColor: UIColor
  let activeColor: UIColor
  let activeTextColor: UIColor
  let longPressActiveColor: UIColor
  let altKeyTextColor: UIColor

  let keyCornerRadius: CGFloat
  let popupCornerRadius: CGFloat
  let keyVerticalMargin: CGFloat
  let keyHorizontalMargin: CGFloat

  let lowerKeyFont: UIFont
  let capitalKeyFont: UIFont
  let modifierKeyFontSize: CGFloat
  let altKeyFont: UIFont
  let popupLowerKeyFont: UIFont
  let popupCapitalKeyFont: UIFont
  let popupLongpressLowerKeyFont: UIFont
  let popupLongpressCapitalKeyFont: UIFont
  let sfSymbolConfiguration: UIImage.SymbolConfiguration

  let altLabelTopAnchorConstant: CGFloat
  let altLabelBottomAnchorConstant: CGFloat
  let popupLongpressKeysPerRow: Int

  static func current(for traits: UITraitCollection) -> DictusTheme {
    let device = DictusDeviceContext.current
    let isDark = traits.userInterfaceStyle == .dark
    let isLegacy = !DictusOSVersion.isIOS26OrNewer

    let keyCornerRadius: CGFloat = isLegacy ? 5.0 : 10.0
    let keyVerticalMargin: CGFloat = isLegacy
      ? (device.isLandscape ? 3.5 : 6.0)
      : (device.isLandscape ? 3.5 : 5.5)
    let sfSymbolConfig = UIImage.SymbolConfiguration(pointSize: device.isLandscape ? 19 : 20, weight: .regular)
    let lowerKeyFont = isLegacy ? UIFont.systemFont(ofSize: 25.0, weight: .light) : UIFont.systemFont(ofSize: 25.0)
    let capitalKeyFont = UIFont.systemFont(ofSize: 22.0)
    let altKeyFont = UIFont.systemFont(ofSize: 13.0)
    let blueLegacy = UIColor(r: 31, g: 126, b: 249)

    if isDark {
      let regularKey = isLegacy ? UIColor.lightGray.withAlphaComponent(0.4) : UIColor(r: 61, g: 61, b: 61)
      let specialKey = isLegacy ? UIColor.gray.withAlphaComponent(0.3) : regularKey
      return DictusTheme(
        appearance: .dark,
        regularKeyColor: regularKey,
        specialKeyColor: specialKey,
        popupColor: isLegacy ? UIColor(r: 109, g: 109, b: 109) : UIColor(r: 83, g: 83, b: 83),
        backgroundColor: .clear,
        textColor: .white,
        inactiveTextColor: .lightGray,
        borderColor: .clear,
        specialKeyBorderColor: .clear,
        keyShadowColor: isLegacy ? UIColor(r: 103, g: 106, b: 110, a: 0.5) : .clear,
        shiftActiveColor: specialKey,
        shiftTintColor: .white,
        popupBorderColor: .clear,
        activeColor: isLegacy ? blueLegacy : UIColor(r: 38, g: 38, b: 38),
        activeTextColor: .white,
        longPressActiveColor: isLegacy ? blueLegacy : UIColor(r: 0, g: 145, b: 255),
        altKeyTextColor: .lightGray,
        keyCornerRadius: keyCornerRadius,
        popupCornerRadius: 12.0,
        keyVerticalMargin: keyVerticalMargin,
        keyHorizontalMargin: 3.0,
        lowerKeyFont: lowerKeyFont,
        capitalKeyFont: capitalKeyFont,
        modifierKeyFontSize: 16.0,
        altKeyFont: altKeyFont,
        popupLowerKeyFont: lowerKeyFont.withSize(lowerKeyFont.pointSize + 10.0),
        popupCapitalKeyFont: capitalKeyFont.withSize(capitalKeyFont.pointSize + 10.0),
        popupLongpressLowerKeyFont: lowerKeyFont,
        popupLongpressCapitalKeyFont: capitalKeyFont,
        sfSymbolConfiguration: sfSymbolConfig,
        altLabelTopAnchorConstant: 0.0,
        altLabelBottomAnchorConstant: 0.0,
        popupLongpressKeysPerRow: 10
      )
    } else {
      return DictusTheme(
        appearance: .light,
        regularKeyColor: .white,
        specialKeyColor: isLegacy ? UIColor(r: 171, g: 177, b: 186) : .white,
        popupColor: .white,
        backgroundColor: .clear,
        textColor: .black,
        inactiveTextColor: UIColor(white: 0.0, alpha: 0.3),
        borderColor: .clear,
        specialKeyBorderColor: .clear,
        keyShadowColor: isLegacy ? UIColor(r: 136, g: 138, b: 141) : .clear,
        shiftActiveColor: .white,
        shiftTintColor: .black,
        popupBorderColor: isLegacy ? UIColor(hue: 0.595, saturation: 0.04, brightness: 0.65, alpha: 1.0) : .clear,
        activeColor: isLegacy ? blueLegacy : UIColor(r: 231, g: 232, b: 236),
        activeTextColor: .white,
        longPressActiveColor: isLegacy ? blueLegacy : UIColor(r: 0, g: 136, b: 255),
        altKeyTextColor: UIColor(white: 0.0, alpha: 0.3),
        keyCornerRadius: keyCornerRadius,
        popupCornerRadius: 12.0,
        keyVerticalMargin: keyVerticalMargin,
        keyHorizontalMargin: 3.0,
        lowerKeyFont: lowerKeyFont,
        capitalKeyFont: capitalKeyFont,
        modifierKeyFontSize: 16.0,
        altKeyFont: altKeyFont,
        popupLowerKeyFont: lowerKeyFont.withSize(lowerKeyFont.pointSize + 16.0),
        popupCapitalKeyFont: capitalKeyFont.withSize(capitalKeyFont.pointSize + 16.0),
        popupLongpressLowerKeyFont: lowerKeyFont,
        popupLongpressCapitalKeyFont: capitalKeyFont,
        sfSymbolConfiguration: sfSymbolConfig,
        altLabelTopAnchorConstant: 0.0,
        altLabelBottomAnchorConstant: 0.0,
        popupLongpressKeysPerRow: 10
      )
    }
  }
}

// MARK: - DictusKeyboardHeightProvider

@MainActor
enum DictusKeyboardHeightProvider {
  static func height(for deviceContext: DictusDeviceContext, traitCollection: UITraitCollection, scale: Double = 1.0) -> CGFloat {
    let base: CGFloat
    if deviceContext.isIPhoneAppRunningOnIPad(traitCollection: traitCollection) {
      let portrait: CGFloat = deviceContext.isLargeIPad ? 328 : 258
      base = deviceContext.isLandscape ? (portrait - 56) : portrait
    } else if deviceContext.isPad {
      base = deviceContext.isLandscape ? 398 : 318
    } else {
      let sizeClass = KeyPlaneSizeClass.forScreen(deviceContext.screenSize)
      switch (sizeClass, deviceContext.isLandscape) {
      case (.large, false): base = 224
      case (_, false): base = 216
      case (.small, true): base = 170
      case (_, true): base = 175
      }
    }
    let validScale = CGFloat(KeyboardSizing.validScale(scale))
    return (base * validScale).rounded()
  }
}

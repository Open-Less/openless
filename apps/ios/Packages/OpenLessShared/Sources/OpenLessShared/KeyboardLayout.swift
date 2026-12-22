import Foundation

// MARK: - KeyboardPage, KeyType & KeyDefinition

public enum KeyboardPage: String, Equatable, Hashable, CaseIterable, Sendable {
  case normal
  case shifted
  case capslock
  case symbols1
  case symbols2
}

public enum KeyType: Hashable, Sendable {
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

  public var triggersOnTouchDown: Bool {
    switch self {
    case .shift, .backspace, .symbols, .shiftSymbols:
      return true
    default:
      return false
    }
  }

  public var triggersOnTouchUp: Bool { !triggersOnTouchDown }
  public var supportsDoubleTap: Bool { self == .shift }
  public var supportsRepeatTrigger: Bool { self == .backspace }

  public var isSpecialKeyStyle: Bool {
    switch self {
    case .input, .spacebar:
      return false
    default:
      return true
    }
  }

  public var isInputKey: Bool {
    if case .input = self { return true }
    return false
  }
}

public struct KeyDefinition: Equatable, Hashable, Sendable {
  public let type: KeyType
  public let widthUnits: CGFloat

  public init(type: KeyType, widthUnits: CGFloat = 1.0) {
    self.type = type
    self.widthUnits = widthUnits
  }

  public func displayTitle(for page: KeyboardPage) -> String? {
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

  public func accessibilityLabel(for page: KeyboardPage, localizer: InterfaceLocalizer) -> String? {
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

public struct KeyboardLayoutDefinition: Equatable, Sendable {
  let language: KeyboardLanguage
  let spaceTitle: String
  let returnTitle: String
  public let longPressVariants: [String: [String]]
  let normal: [[KeyDefinition]]
  let shifted: [[KeyDefinition]]
  let symbols1: [[KeyDefinition]]
  let symbols2: [[KeyDefinition]]

  public func rows(for page: KeyboardPage, divided: Bool = false) -> [[KeyDefinition]] {
    let rows = switch page {
    case .normal: normal
    case .shifted, .capslock: shifted
    case .symbols1: symbols1
    case .symbols2: symbols2
    }
    guard divided else { return rows }
    let seam = KeyDefinition(type: .spacer, widthUnits: 0)
    return rows.map { row in
      if let index = row.firstIndex(where: {
        if case .spacebar = $0.type { return true }
        return false
      }) {
        let space = KeyDefinition(type: row[index].type, widthUnits: row[index].widthUnits / 2)
        return Array(row[..<index]) + [space, seam, space] + Array(row[(index + 1)...])
      }
      // Q–T / Y–P, A–G / H–L and Shift–V / B–Delete. The outer half-key
      // spacers belong to the straight keyboard only.
      var keys = row.filter { $0.type != .spacer }
      keys.insert(seam, at: (keys.count + 1) / 2)
      return keys
    }
  }
}

// MARK: - 4-Page Dynamic Layout Generator (KEYBOARD.md §2.2)

public enum OpenLessKeyboardLayouts {
  private static let longPressVariants: [String: [String]] = [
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
  private static func bottomRow(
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

  public static func build(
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

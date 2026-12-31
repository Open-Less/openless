import Foundation

/// Presentation language only. Never pass this value to ASR or translation APIs.
public enum AppLanguage: String, CaseIterable, Codable, Sendable {
  case system
  case zhHans = "zh-Hans"
  case en = "en"

  public var locale: Locale {
    switch self {
    case .system: return Locale(identifier: resourceLanguage())
    case .zhHans: return Locale(identifier: "zh-Hans")
    case .en: return Locale(identifier: "en")
    }
  }

  public func resolvedLocale(
    preferredLanguages: [String] = Locale.preferredLanguages,
    currentLocale: Locale = .current
  ) -> Locale {
    Locale(identifier: resourceLanguage(preferredLanguages: preferredLanguages, currentLocale: currentLocale))
  }

  public func resourceLanguage(
    preferredLanguages: [String] = Locale.preferredLanguages,
    currentLocale: Locale = .current
  ) -> String {
    guard self == .system else { return rawValue }
    for identifier in preferredLanguages {
      let lower = identifier.lowercased()
      if lower.hasPrefix("zh") { return "zh-Hans" }
      if lower.hasPrefix("en") { return "en" }
    }
    if currentLocale.language.languageCode?.identifier == "zh" {
      return "zh-Hans"
    }
    return "en"
  }
}

public enum AppAppearance: String, CaseIterable, Codable, Sendable {
  case system
  case light
  case dark
}

public enum AppAccentColor: String, CaseIterable, Codable, Sendable {
  case blue
  case indigo
  case teal
  case green
  case orange
  case pink
  case graphite

  /// Canonical RGB hex values for SwiftUI & UIKit rendering.
  public var hexRGB: UInt32 {
    switch self {
    case .blue: return 0x3D7EFF
    case .indigo: return 0x5856D6
    case .teal: return 0x14B8A6
    case .green: return 0x22C55E
    case .orange: return 0xF97316
    case .pink: return 0xEC4899
    case .graphite: return 0x64748B
    }
  }
}

/// Separate bounded Mailbox record for UI appearance & language across App and Keyboard.
public struct InterfacePreferences: Codable, Equatable, Sendable {
  public static let mailboxKey = "interface.preferences.v2"

  public let version: Int
  public var language: AppLanguage
  public var appearance: AppAppearance
  public var accentColor: AppAccentColor

  public init(
    language: AppLanguage = .system,
    appearance: AppAppearance = .system,
    accentColor: AppAccentColor = .blue
  ) {
    self.version = 2
    self.language = language
    self.appearance = appearance
    self.accentColor = accentColor
  }

  private enum CodingKeys: String, CodingKey {
    case version, language, appearance, accentColor, theme
  }

  public init(from decoder: Decoder) throws {
    let c = try decoder.container(keyedBy: CodingKeys.self)
    let version = try c.decodeIfPresent(Int.self, forKey: .version) ?? 2
    guard version == 1 || version == 2 else {
      self.init()
      return
    }
    let languageRaw = try c.decodeIfPresent(String.self, forKey: .language) ?? ""
    let appearanceRaw = try c.decodeIfPresent(String.self, forKey: .appearance)
      ?? c.decodeIfPresent(String.self, forKey: .theme)
      ?? ""
    let accentRaw = try c.decodeIfPresent(String.self, forKey: .accentColor) ?? ""
    self.init(
      language: AppLanguage(rawValue: languageRaw) ?? .system,
      appearance: AppAppearance(rawValue: appearanceRaw) ?? .system,
      accentColor: AppAccentColor(rawValue: accentRaw) ?? .blue
    )
  }

  public func encode(to encoder: Encoder) throws {
    var c = encoder.container(keyedBy: CodingKeys.self)
    try c.encode(version, forKey: .version)
    try c.encode(language, forKey: .language)
    try c.encode(appearance, forKey: .appearance)
    try c.encode(accentColor, forKey: .accentColor)
  }

  public static func resolved(
    shared: InterfacePreferences?,
    hasFullAccess: Bool
  ) -> InterfacePreferences {
    hasFullAccess ? (shared ?? InterfacePreferences()) : InterfacePreferences()
  }
}

/// App-local `UserDefaults` persistence for interface preferences.
public struct InterfacePreferenceStore {
  public static let languageKey = "ol.ios.interfaceLanguage"
  public static let appearanceKey = "ol.ios.appTheme"
  public static let accentColorKey = "ol.ios.accentColor"

  private let defaults: any PreferenceStore

  public init(defaults: any PreferenceStore = UserDefaults.standard) {
    self.defaults = defaults
  }

  public func load() -> InterfacePreferences {
    InterfacePreferences(
      language: AppLanguage(rawValue: defaults.string(forKey: Self.languageKey) ?? "") ?? .system,
      appearance: AppAppearance(rawValue: defaults.string(forKey: Self.appearanceKey) ?? "") ?? .system,
      accentColor: AppAccentColor(rawValue: defaults.string(forKey: Self.accentColorKey) ?? "") ?? .blue
    )
  }

  public func save(_ preferences: InterfacePreferences) {
    defaults.set(preferences.language.rawValue, forKey: Self.languageKey)
    defaults.set(preferences.appearance.rawValue, forKey: Self.appearanceKey)
    defaults.set(preferences.accentColor.rawValue, forKey: Self.accentColorKey)
  }
}

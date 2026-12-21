import Combine
import Foundation
import OpenLessShared
import SwiftUI

/// MainActor observable wrapper around `OpenLessShared.InterfacePreferences`.
/// Saves immediately to local `UserDefaults` and projects into the App Group `Mailbox`
/// so the Keyboard Extension reflects language, dark/light appearance, and accent color instantaneously.
@MainActor
final class AppInterfacePreferences: ObservableObject {
  typealias SyncWriter = @MainActor (OpenLessShared.InterfacePreferences) throws -> Void

  @Published private(set) var preferences: OpenLessShared.InterfacePreferences
  @Published private(set) var syncWarning: String?

  private let store: InterfacePreferenceStore
  private var syncWriter: SyncWriter?

  var language: AppLanguage {
    get { preferences.language }
    set { update { $0.language = newValue } }
  }

  var appearance: AppAppearance {
    get { preferences.appearance }
    set { update { $0.appearance = newValue } }
  }

  var accentColor: AppAccentColor {
    get { preferences.accentColor }
    set { update { $0.accentColor = newValue } }
  }

  var locale: Locale {
    preferences.language.locale
  }

  var localizer: InterfaceLocalizer {
    InterfaceLocalizer(language: preferences.language)
  }

  var colorScheme: ColorScheme? {
    switch preferences.appearance {
    case .system: nil
    case .light: .light
    case .dark: .dark
    }
  }

  var accentSwiftUIColor: Color {
    AppDesign.accentColor(for: preferences.accentColor)
  }

  init(
    store: InterfacePreferenceStore = InterfacePreferenceStore(),
    syncWriter: SyncWriter? = nil
  ) {
    self.store = store
    let loaded = store.load()
    self.preferences = loaded
    self.syncWriter = syncWriter
    AppDesign.setAccentColor(loaded.accentColor)
    KeyboardThemeColors.setAccentColor(loaded.accentColor)
  }

  func attachSyncWriter(_ writer: SyncWriter?) {
    syncWriter = writer
    syncToSharedContainer()
  }

  func update(_ mutation: (inout OpenLessShared.InterfacePreferences) -> Void) {
    var next = preferences
    mutation(&next)
    guard next != preferences else { return }
    AppDesign.setAccentColor(next.accentColor)
    KeyboardThemeColors.setAccentColor(next.accentColor)
    preferences = next
    store.save(next)
    syncToSharedContainer()
  }

  func retrySync() {
    syncToSharedContainer()
  }

  private func syncToSharedContainer() {
    guard let syncWriter else {
      syncWarning = nil
      return
    }
    do {
      try syncWriter(preferences)
      syncWarning = nil
    } catch {
      syncWarning = "偏好已保存在应用中，但未能同步到键盘。"
    }
  }
}

extension AppLanguage {
  var displayTitle: String {
    switch self {
    case .system: "跟随系统"
    case .zhHans: "简体中文"
    case .en: "English"
    }
  }
}

extension AppAppearance {
  var displayTitle: String {
    switch self {
    case .system: "跟随系统"
    case .light: "浅色"
    case .dark: "深色"
    }
  }
}

extension AppAccentColor {
  var displayTitle: String {
    switch self {
    case .blue: "晴空蓝"
    case .indigo: "靛蓝"
    case .teal: "青绿"
    case .green: "翠绿"
    case .orange: "活力橙"
    case .pink: "莓果粉"
    case .graphite: "石墨灰"
    }
  }
}

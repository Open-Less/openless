import Combine
import Foundation
import OpenLessShared
import SwiftUI
import UIKit

enum AppAccent: String, CaseIterable, Identifiable {
  case openLess, sky, cyan, indigo, emerald

  var id: Self { self }

  var title: LocalizedStringKey {
    switch self {
    case .openLess: "OpenLess 蓝"
    case .sky: "天空蓝"
    case .cyan: "青碧"
    case .indigo: "靛紫"
    case .emerald: "翡翠"
    }
  }

  var swatch: Color {
    switch self {
    case .openLess: Color(rgb: 0x2B5EED)
    case .sky: Color(rgb: 0x0A84FF)
    case .cyan: Color(rgb: 0x0EA5E9)
    case .indigo: Color(rgb: 0x5856D6)
    case .emerald: Color(rgb: 0x10B981)
    }
  }

  var foreground: Color {
    switch self {
    case .openLess: AppDesign.accent
    case .sky: Color(uiColor: .systemBlue)
    case .cyan: Color(uiColor: .systemTeal)
    case .indigo: Color(uiColor: .systemIndigo)
    case .emerald: Color(uiColor: .systemGreen)
    }
  }
}

enum AppCanvasStyle: String, CaseIterable, Identifiable {
  case sky, plain
  var id: Self { self }
  var title: LocalizedStringKey { self == .sky ? "天蓝渐变" : "纯净灰白" }
}

private struct AppAccentKey: EnvironmentKey { static let defaultValue = AppAccent.openLess }
private struct AppCanvasStyleKey: EnvironmentKey { static let defaultValue = AppCanvasStyle.sky }

extension EnvironmentValues {
  var appAccent: AppAccent {
    get { self[AppAccentKey.self] }
    set { self[AppAccentKey.self] = newValue }
  }

  var appCanvasStyle: AppCanvasStyle {
    get { self[AppCanvasStyleKey.self] }
    set { self[AppCanvasStyleKey.self] = newValue }
  }
}

/// A single app-owned presentation model; no dependency on speech or Core settings.
@MainActor
final class InterfacePreferences: ObservableObject {
  @Published private(set) var value: SharedInterfacePreferences
  @Published private(set) var sharingFailed = false
  private let store: InterfacePreferenceStore
  private let defaults: UserDefaults
  private var mailbox: Mailbox?
  private var sharedStateChanged: (() -> Void)?

  @Published var accent: AppAccent {
    didSet { defaults.set(accent.rawValue, forKey: "ol.ios.appAccent") }
  }
  @Published var canvasStyle: AppCanvasStyle {
    didSet { defaults.set(canvasStyle.rawValue, forKey: "ol.ios.appCanvasStyle") }
  }

  init(defaults: UserDefaults = .standard) {
    self.defaults = defaults
    store = InterfacePreferenceStore(defaults: defaults)
    value = store.load()
    accent = AppAccent(rawValue: defaults.string(forKey: "ol.ios.appAccent") ?? "") ?? .openLess
    canvasStyle = AppCanvasStyle(rawValue: defaults.string(forKey: "ol.ios.appCanvasStyle") ?? "") ?? .sky
  }

  var language: InterfaceLanguage {
    get { value.language }
    set { update(language: newValue, theme: value.theme) }
  }
  var theme: InterfaceTheme {
    get { value.theme }
    set { update(language: value.language, theme: newValue) }
  }
  var locale: Locale { language.locale }
  var localizer: InterfaceLocalizer { InterfaceLocalizer(language: language) }
  var colorScheme: ColorScheme? {
    switch theme { case .system: nil; case .light: .light; case .dark: .dark }
  }

  /// Attach the existing app mailbox; opening shared storage is owned by AppController.
  func connect(mailbox: Mailbox?, stateChanged: @escaping () -> Void) {
    self.mailbox = mailbox
    sharedStateChanged = stateChanged
    publish()
  }

  /// Call on foreground if another app settings surface still writes AppStorage.
  func reload() {
    value = store.load()
    publish()
  }

  func retrySharing() { publish() }

  private func update(language: InterfaceLanguage, theme: InterfaceTheme) {
    let next = SharedInterfacePreferences(language: language, theme: theme)
    guard next != value else { return }
    value = next
    store.save(next)
    publish()
  }

  private func publish() {
    guard let mailbox else { sharingFailed = false; return }
    do {
      try mailbox.set(value, for: SharedInterfacePreferences.mailboxKey)
      sharingFailed = false
      sharedStateChanged?()
    } catch { sharingFailed = true }
  }
}

import OpenLessShared
import SwiftUI

/// Observe presentation changes without replacing RootView or its active speech state.
struct InterfacePreferenceModifier: ViewModifier {
  @ObservedObject var preferences: InterfacePreferences
  func body(content: Content) -> some View {
    content
      .environmentObject(preferences)
      .environment(\.locale, preferences.locale)
      .preferredColorScheme(preferences.colorScheme)
  }
}

/// Interface Language & Appearance subpage (S23). Concise copy with Liquid Glass nav bar.
struct InterfacePreferencesView: View {
  @ObservedObject var preferences: InterfacePreferences

  private var languageSummary: String {
    switch preferences.language {
    case .system: preferences.localizer.text("跟随系统")
    case .simplifiedChinese: "简体中文"
    case .english: "English"
    }
  }

  private var themeSummary: String {
    switch preferences.theme {
    case .system: preferences.localizer.text("跟随系统")
    case .light: preferences.localizer.text("浅色")
    case .dark: preferences.localizer.text("深色")
    }
  }

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: preferences.localizer.text("界面语言与外观"))

      ScrollView {
        VStack(alignment: .leading, spacing: 20) {
          VStack(spacing: 0) {
            NavigationLink {
              SettingsOptionSelectionView(
                title: preferences.localizer.text("界面语言"),
                options: [
                  .init(value: InterfaceLanguage.system, title: preferences.localizer.text("跟随系统"), localized: false),
                  .init(value: InterfaceLanguage.simplifiedChinese, title: "简体中文", localized: false),
                  .init(value: InterfaceLanguage.english, title: "English", localized: false),
                ],
                selection: Binding(get: { preferences.language }, set: { preferences.language = $0 })
              )
            } label: {
              HStack(spacing: 12) {
                IconTile(icon: .globe, size: 28)
                Text(preferences.localizer.text("界面语言"))
                  .font(.body)
                  .foregroundStyle(.primary)
                Spacer(minLength: 8)
                Text(verbatim: languageSummary)
                  .font(.body)
                  .foregroundStyle(AppDesign.ink2)
                  .lineLimit(1)
                KubaiIconView(.chevR, size: 15, strokeWidth: 2.1, color: AppDesign.ink3)
              }
              .padding(.horizontal, 16)
              .frame(minHeight: AppDesign.rowMinHeight)
              .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("interfaceLanguagePicker")

            Divider().padding(.leading, 56)

            NavigationLink {
              SettingsOptionSelectionView(
                title: preferences.localizer.text("应用与键盘外观"),
                options: [
                  .init(value: InterfaceTheme.system, title: preferences.localizer.text("跟随系统"), localized: false),
                  .init(value: InterfaceTheme.light, title: preferences.localizer.text("浅色"), localized: false),
                  .init(value: InterfaceTheme.dark, title: preferences.localizer.text("深色"), localized: false),
                ],
                selection: Binding(get: { preferences.theme }, set: { preferences.theme = $0 })
              )
            } label: {
              HStack(spacing: 12) {
                IconTile(icon: .brush, size: 28)
                Text(preferences.localizer.text("应用与键盘外观"))
                  .font(.body)
                  .foregroundStyle(.primary)
                Spacer(minLength: 8)
                Text(verbatim: themeSummary)
                  .font(.body)
                  .foregroundStyle(AppDesign.ink2)
                  .lineLimit(1)
                KubaiIconView(.chevR, size: 15, strokeWidth: 2.1, color: AppDesign.ink3)
              }
              .padding(.horizontal, 16)
              .frame(minHeight: AppDesign.rowMinHeight)
              .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("interfaceThemePicker")
          }
          .groupedInsetCard()

          if preferences.sharingFailed {
            VStack(alignment: .leading, spacing: 10) {
              Label(preferences.localizer.text("偏好已保存在应用中，但未能同步到键盘。"), systemImage: "exclamationmark.triangle")
                .font(.footnote)
                .foregroundStyle(AppDesign.ink2)
              Button(preferences.localizer.text("重试同步外观偏好")) {
                preferences.retrySharing()
              }
              .font(.footnote.weight(.semibold))
              .foregroundStyle(AppDesign.accent)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .productCard(padding: 14)
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 8)
        .padding(.bottom, 24)
      }
      .dockScrollClearance()
    }
    .background(AppDesign.canvas)
    .background(InteractivePopEnabler().frame(width: 0, height: 0))
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
    .environment(\.locale, preferences.locale)
    .preferredColorScheme(preferences.colorScheme)
  }
}

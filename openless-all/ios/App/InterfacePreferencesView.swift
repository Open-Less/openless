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

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: preferences.localizer.text("界面语言与外观"))

      ScrollView {
        VStack(alignment: .leading, spacing: 20) {
          SettingsCard(title: preferences.localizer.text("界面语言")) {
            HStack {
              Text(preferences.localizer.text("界面语言"))
                .foregroundStyle(.primary)
              Spacer()
              Picker("", selection: Binding(get: { preferences.language }, set: { preferences.language = $0 })) {
                Text(preferences.localizer.text("跟随系统")).tag(InterfaceLanguage.system)
                Text(verbatim: "简体中文").tag(InterfaceLanguage.simplifiedChinese)
                Text(verbatim: "English").tag(InterfaceLanguage.english)
              }
              .labelsHidden()
              .pickerStyle(.menu)
              .tint(AppDesign.ink2)
              .accessibilityIdentifier("interfaceLanguagePicker")
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 50)
          }

          SettingsCard(title: preferences.localizer.text("外观")) {
            HStack {
              Text(preferences.localizer.text("应用与键盘外观"))
                .foregroundStyle(.primary)
              Spacer()
              Picker("", selection: Binding(get: { preferences.theme }, set: { preferences.theme = $0 })) {
                Text(preferences.localizer.text("跟随系统")).tag(InterfaceTheme.system)
                Text(preferences.localizer.text("浅色")).tag(InterfaceTheme.light)
                Text(preferences.localizer.text("深色")).tag(InterfaceTheme.dark)
              }
              .labelsHidden()
              .pickerStyle(.menu)
              .tint(AppDesign.ink2)
              .accessibilityIdentifier("interfaceThemePicker")
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 50)
          }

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
        .padding(.bottom, 32)
      }
    }
    .background(AppDesign.canvas)
    .background(InteractivePopEnabler().frame(width: 0, height: 0))
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
    .environment(\.locale, preferences.locale)
    .preferredColorScheme(preferences.colorScheme)
  }
}

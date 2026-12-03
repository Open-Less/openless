import OpenLessShared
import SwiftUI

// MARK: - L2 Interface Preferences Screen

struct InterfacePreferencesScreen: View {
  @ObservedObject var preferences: InterfacePreferences
  @ObservedObject var dialogAPI: DialogAPI

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "外观主题")
          FlatGroupContainer {
            HStack {
              Text("界面外观")
                .font(.body)
                .foregroundStyle(AppDesign.ink)
              Spacer()
              Picker("界面外观", selection: $preferences.theme) {
                ForEach(InterfaceTheme.allCases, id: \.self) { theme in
                  Text(themeTitle(theme)).tag(theme)
                }
              }
              .pickerStyle(.menu)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 52)
          }
        }

        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "界面语言")
          FlatGroupContainer {
            HStack {
              Text("显示语言")
                .font(.body)
                .foregroundStyle(AppDesign.ink)
              Spacer()
              Picker("显示语言", selection: $preferences.language) {
                ForEach(InterfaceLanguage.allCases, id: \.self) { lang in
                  Text(languageTitle(lang)).tag(lang)
                }
              }
              .pickerStyle(.menu)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 52)
          }
        }

        if preferences.sharingFailed {
          RigidCardContainer(
            cornerRadius: AppDesign.Radius.control,
            fillColor: Color.orange.opacity(0.10),
            strokeColor: Color.orange.opacity(0.30)
          ) {
            HStack {
              Text("未能同步外观设置至扩展键盘")
                .font(.footnote)
                .foregroundStyle(Color.orange)
              Spacer()
              Button("重试") {
                preferences.retrySharing()
                dialogAPI.showToast("已重新尝试同步", tone: .info)
              }
              .font(.footnote.weight(.semibold))
              .foregroundStyle(AppDesign.accent)
            }
            .padding(12)
          }
        }
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle("界面与语言")
    .navigationBarTitleDisplayMode(.inline)
  }

  private func themeTitle(_ theme: InterfaceTheme) -> String {
    switch theme {
    case .system: "跟随系统"
    case .light: "浅色"
    case .dark: "深色"
    }
  }

  private func languageTitle(_ language: InterfaceLanguage) -> String {
    switch language {
    case .system: "跟随系统"
    case .simplifiedChinese: "简体中文"
    case .english: "English"
    }
  }
}

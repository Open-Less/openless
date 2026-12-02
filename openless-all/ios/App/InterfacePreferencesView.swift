import OpenLessShared
import SwiftUI

extension InterfaceLanguage {
  var displayTitle: String {
    switch self {
    case .system: "跟随系统"
    case .simplifiedChinese: "简体中文"
    case .english: "English"
    }
  }
}

extension InterfaceTheme {
  var displayTitle: String {
    switch self {
    case .system: "跟随系统"
    case .light: "浅色"
    case .dark: "深色"
    }
  }
}

struct InterfacePreferencesView: View {
  @ObservedObject var preferences: InterfacePreferences
  @ObservedObject var dialogAPI: DialogAPI

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "界面语言")
          FlatGroupContainer {
            ForEach(Array(InterfaceLanguage.allCases.enumerated()), id: \.element) { index, lang in
              if index > 0 { FlatRowDivider() }
              Button {
                AppHaptics.selection()
                preferences.language = lang
                dialogAPI.showToast("已切换界面语言：\(lang.displayTitle)", tone: .success)
              } label: {
                HStack {
                  Text(lang.displayTitle)
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(AppDesign.ink)
                  Spacer()
                  if preferences.language == lang {
                    Image(systemName: "checkmark")
                      .font(.subheadline.weight(.semibold))
                      .foregroundStyle(AppDesign.accent)
                  }
                }
                .padding(.horizontal, 16)
                .frame(height: 50)
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
            }
          }
        }

        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "应用与键盘外观")
          FlatGroupContainer {
            ForEach(Array(InterfaceTheme.allCases.enumerated()), id: \.element) { index, theme in
              if index > 0 { FlatRowDivider() }
              Button {
                AppHaptics.selection()
                preferences.theme = theme
                dialogAPI.showToast("外观已设为\(theme.displayTitle)", tone: .success)
              } label: {
                HStack {
                  Text(theme.displayTitle)
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(AppDesign.ink)
                  Spacer()
                  if preferences.theme == theme {
                    Image(systemName: "checkmark")
                      .font(.subheadline.weight(.semibold))
                      .foregroundStyle(AppDesign.accent)
                  }
                }
                .padding(.horizontal, 16)
                .frame(height: 50)
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
            }
          }
        }

        if preferences.sharingFailed {
          Button {
            preferences.retrySharing()
          } label: {
            Text("重试同步外观至键盘扩展")
              .font(.footnote.weight(.semibold))
              .foregroundStyle(AppDesign.accent)
          }
          .padding(.horizontal, 6)
        }
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges([.top, .bottom])
    .navigationTitle("界面语言与外观")
    .navigationBarTitleDisplayMode(.inline)
  }
}

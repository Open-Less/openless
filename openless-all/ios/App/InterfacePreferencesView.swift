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
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 14) {
        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "外观模式")
          Picker("应用与键盘外观", selection: $preferences.theme) {
            ForEach(InterfaceTheme.allCases, id: \.self) { theme in
              Text(LocalizedStringKey(theme.displayTitle)).tag(theme)
            }
          }
          .pickerStyle(.segmented)
          .flatCard(padding: 14)
        }

        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "主题颜色")
          VStack(alignment: .leading, spacing: 12) {
            HStack {
              Text("强调色").font(.callout.weight(.medium))
              Spacer()
              Text(preferences.accent.title).font(.footnote).foregroundStyle(AppDesign.inkSecondary)
            }
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 44), spacing: 8)], spacing: 8) {
              ForEach(AppAccent.allCases) { accent in
                Button {
                  AppHaptics.selection()
                  preferences.accent = accent
                } label: {
                  Circle()
                    .fill(accent.swatch)
                    .frame(width: 30, height: 30)
                    .overlay {
                      if preferences.accent == accent {
                        Image(systemName: "checkmark").font(.caption.bold()).foregroundStyle(.white)
                      }
                    }
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Text(accent.title))
                .accessibilityAddTraits(preferences.accent == accent ? .isSelected : [])
              }
            }
          }
          .flatCard(padding: 14)
        }

        VStack(alignment: .leading, spacing: 10) {
          Text("浅色背景底布").font(.callout.weight(.medium))
          SlidingSegmentPicker(options: AppCanvasStyle.allCases, selection: $preferences.canvasStyle) { $0.title }
        }
        .flatCard(padding: 14)

        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "语言")
          FlatGroupContainer {
            HStack {
              Text("界面语言").font(.callout)
              Spacer()
              Picker("界面语言", selection: $preferences.language) {
                ForEach(InterfaceLanguage.allCases, id: \.self) { language in
                  Text(LocalizedStringKey(language.displayTitle)).tag(language)
                }
              }
              .labelsHidden()
              .pickerStyle(.menu)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 50)
          }
        }

        if preferences.sharingFailed {
          Button {
            preferences.retrySharing()
          } label: {
            Text("重试同步外观至键盘扩展")
              .font(.footnote.weight(.semibold))
              .foregroundStyle(preferences.accent.foreground)
          }
          .padding(.horizontal, 6)
        }
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges([.top, .bottom])
    .navigationTitle("界面语言与外观")
    .navigationBarTitleDisplayMode(.large)
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.gentle, reduceMotion: reduceMotion), value: preferences.canvasStyle)
    .onChange(of: preferences.language) { language in
      dialogAPI.showToast(preferences.localizer.text(language.displayTitle), tone: .success)
    }
  }
}

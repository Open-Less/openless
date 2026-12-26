import OpenLessShared
import SwiftUI

// MARK: - L2 Interface Preferences Screen (P13: Language, Flat 2D Dark/Light Appearance & Accent Swatches)

struct InterfacePreferencesScreen: View {
  @ObservedObject var preferences: AppInterfacePreferences
  @Namespace private var swatchNS
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.scenePhase) private var scenePhase

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "界面语言")
          FlatGroupContainer {
            HStack {
              Text("界面语言")
                .font(.body)
                .foregroundStyle(AppDesign.ink)
              Spacer()
              Picker(
                "界面语言",
                selection: Binding(
                  get: { preferences.language },
                  set: { preferences.language = $0 }
                )
              ) {
                ForEach(AppLanguage.allCases, id: \.self) { lang in
                  Text(lang.displayTitle).tag(lang)
                }
              }
              .pickerStyle(.menu)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 52)
          }
          Text("仅更改界面文字，不会更改语音识别方式、翻译目标或键盘布局。")
            .font(.caption)
            .foregroundStyle(AppDesign.inkSecondary)
            .padding(.horizontal, 6)
            .padding(.top, 8)
        }

        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "外观")
          FlatGroupContainer {
            HStack {
              Text("应用外观")
                .font(.body)
                .foregroundStyle(AppDesign.ink)
              Spacer()
              Picker(
                "应用外观",
                selection: Binding(
                  get: { preferences.appearance },
                  set: { preferences.appearance = $0 }
                )
              ) {
                ForEach(AppAppearance.allCases, id: \.self) { theme in
                  Text(theme.displayTitle).tag(theme)
                }
              }
              .pickerStyle(.menu)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 52)
          }
        }

        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "强调色")
          FlatGroupContainer {
            LiquidGlassGroup(spacing: 12) {
              HStack(spacing: 12) {
                ForEach(AppAccentColor.allCases, id: \.self) { swatch in
                  let selected = preferences.accentColor == swatch
                  let swatchColor = Color(rgb: swatch.hexRGB)
                  Button {
                    AppHaptics.selection()
                    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
                      preferences.accentColor = swatch
                    }
                  } label: {
                    ZStack {
                      Circle()
                        .fill(swatchColor.opacity(0.42))
                        .frame(width: 32, height: 32)
                        .liquidGlassProminent(tint: swatchColor, shape: Circle(), interactive: true)
                      if selected {
                        Circle()
                          .strokeBorder(AppDesign.ink, lineWidth: 2)
                          .frame(width: 40, height: 40)
                          .matchedGeometryIfMotion(id: "accent-ring", in: swatchNS, reduceMotion: reduceMotion)
                      }
                    }
                    .frame(maxWidth: .infinity)
                  }
                  .buttonStyle(LiquidGlassPressButtonStyle())
                  .accessibilityLabel(swatch.displayTitle)
                }
              }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 14)
          }
        }

        AnimatedHeightReveal(isExpanded: preferences.syncWarning != nil) {
          if let warning = preferences.syncWarning {
            RigidCardContainer {
              VStack(alignment: .leading, spacing: 10) {
                Text(warning)
                  .font(.caption)
                  .foregroundStyle(.orange)
                Button {
                  AppHaptics.selection()
                  preferences.retrySync()
                } label: {
                  Text("重试同步外观偏好")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(AppDesign.accent)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 7)
                    .contentShape(Capsule())
                    .liquidGlassCapsule(interactive: true, tint: AppDesign.accent)
                }
                .buttonStyle(LiquidGlassPressButtonStyle())
              }
              .padding(14)
              .frame(maxWidth: .infinity, alignment: .leading)
            }
          }
        }
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle("界面语言与外观")
    .navigationBarTitleDisplayMode(.inline)
    .onChange(of: scenePhase) { phase in
      if phase == .active, preferences.syncWarning != nil {
        preferences.retrySync()
      }
    }
  }
}

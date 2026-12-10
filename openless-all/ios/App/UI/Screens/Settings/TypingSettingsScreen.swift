import OpenLessShared
import SwiftUI
import UIKit

// MARK: - L2 Typing Settings Screen (P12)

struct TypingSettingsScreen: View {
  @ObservedObject var voice: VoiceSessionUseCase

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "默认打字布局")
          FlatGroupContainer {
            HStack {
              Text("默认打字布局")
                .font(.body)
                .foregroundStyle(AppDesign.ink)
              Spacer()
              Picker(
                "默认打字布局",
                selection: Binding(
                  get: { voice.preferences.language },
                  set: { next in voice.updatePreferences { $0.language = next } }
                )
              ) {
                ForEach(KeyboardLanguage.allCases, id: \.self) { lang in
                  Text(lang == .chinese ? "中文全拼" : "英文键盘").tag(lang)
                }
              }
              .pickerStyle(.menu)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 52)
          }
        }

        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "反馈")
          FlatGroupContainer {
            HStack {
              Text("震动强度")
                .font(.body)
                .foregroundStyle(AppDesign.ink)
              Spacer()
              Picker(
                "震动强度",
                selection: Binding(
                  get: { voice.preferences.hapticStrength },
                  set: { next in
                    previewHaptic(next)
                    voice.updatePreferences { $0.hapticStrength = next }
                  }
                )
              ) {
                Text("关闭").tag(HapticFeedbackStrength.off)
                Text("轻柔").tag(HapticFeedbackStrength.light)
                Text("标准").tag(HapticFeedbackStrength.medium)
                Text("强劲").tag(HapticFeedbackStrength.heavy)
              }
              .pickerStyle(.menu)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 52)
            FlatRowDivider()
            toggleRow(
              title: "按键声音",
              isOn: Binding(
                get: { voice.preferences.keyClickSound },
                set: { next in voice.updatePreferences { $0.keyClickSound = next } }
              )
            )
          }
        }

        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "智能输入")
          FlatGroupContainer {
            toggleRow(
              title: "句首自动大写",
              isOn: Binding(
                get: { voice.preferences.autoCapitalization },
                set: { next in voice.updatePreferences { $0.autoCapitalization = next } }
              )
            )
            FlatRowDivider()
            toggleRow(
              title: "智能标点",
              isOn: Binding(
                get: { voice.preferences.smartPunctuation },
                set: { next in voice.updatePreferences { $0.smartPunctuation = next } }
              )
            )
            FlatRowDivider()
            toggleRow(
              title: "英文联想与自动纠错",
              isOn: Binding(
                get: { voice.preferences.englishPredictions },
                set: { next in voice.updatePreferences { $0.englishPredictions = next } }
              )
            )
            FlatRowDivider()
            toggleRow(
              title: "模糊拼音",
              isOn: Binding(
                get: { voice.preferences.fuzzyPinyin },
                set: { next in voice.updatePreferences { $0.fuzzyPinyin = next } }
              )
            )
          }
        }
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle("默认打字布局")
    .navigationBarTitleDisplayMode(.inline)
  }

  private func toggleRow(title: String, isOn: Binding<Bool>) -> some View {
    Toggle(title, isOn: isOn)
      .font(.body)
      .foregroundStyle(AppDesign.ink)
      .padding(.horizontal, 16)
      .frame(minHeight: 52)
  }

  private func previewHaptic(_ strength: HapticFeedbackStrength) {
    switch strength {
    case .off:
      return
    case .light:
      let generator = UIImpactFeedbackGenerator(style: .light)
      generator.prepare()
      generator.impactOccurred(intensity: 0.45)
    case .medium:
      let generator = UIImpactFeedbackGenerator(style: .medium)
      generator.prepare()
      generator.impactOccurred(intensity: 0.78)
    case .heavy:
      let generator = UIImpactFeedbackGenerator(style: .heavy)
      generator.prepare()
      generator.impactOccurred(intensity: 0.95)
    }
  }
}

import OpenLessShared
import SwiftUI

/// Unified Keyboard Layout & Feedback subpage (S21).
/// Groups typing layout, translation output language, height/feel, and background keep-alive.
struct KeyboardLayoutFeedbackView: View {
  @ObservedObject var controller: AppController
  var onOpenStyles: (() -> Void)? = nil

  private var translationTargets: [KeyboardVoiceOption] {
    controller.snapshot.configuredVoiceCapabilities?.translationTargets ?? []
  }

  private var scalePercent: Int {
    Int((KeyboardSizing.validScale(controller.preferences.keyboardScale) * 100).rounded())
  }

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: "键盘布局与反馈")

      ScrollView {
        VStack(alignment: .leading, spacing: 20) {
          SettingsCard(title: "输入与布局") {
            HStack(spacing: 12) {
              IconTile(icon: .translate, size: 28)
              Text("翻译输出语言").foregroundStyle(.primary)
              Spacer(minLength: 8)
              Picker("", selection: $controller.preferences.translationOutputLanguage) {
                Text("选择目标语言").tag(String?.none)
                if let selected = controller.preferences.translationOutputLanguage,
                  !translationTargets.contains(where: { $0.id == selected }) {
                  Text("目标语言已不可用").tag(Optional(selected))
                }
                ForEach(translationTargets, id: \.id) {
                  Text(verbatim: $0.title).tag(Optional($0.id))
                }
              }
              .labelsHidden()
              .pickerStyle(.menu)
              .tint(AppDesign.ink2)
              .accessibilityIdentifier("keyboardOutputLanguagePicker")
              .disabled(controller.styleLibraryActivityBusy)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 50)

            if controller.snapshot.configuredVoiceCapabilities?.canTranslate != true || translationTargets.isEmpty,
              let onOpenStyles {
              Divider().padding(.leading, 56)
              Button(action: onOpenStyles) {
                HStack(spacing: 12) {
                  Color.clear.frame(width: 28, height: 28)
                  Text("配置翻译").foregroundStyle(AppDesign.accent)
                  Spacer()
                  KubaiIconView(.chevR, size: 14, strokeWidth: 2, color: AppDesign.ink3)
                }
                .padding(.horizontal, 16)
                .frame(minHeight: 46)
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
            }

            Divider().padding(.leading, 56)

            HStack(spacing: 12) {
              IconTile(icon: .globe, size: 28)
              Text("默认打字布局").foregroundStyle(.primary)
              Spacer(minLength: 8)
              Picker("", selection: $controller.preferences.language) {
                ForEach(KeyboardLanguage.allCases, id: \.self) {
                  Text(LocalizedStringKey($0.title)).tag($0)
                }
              }
              .labelsHidden()
              .pickerStyle(.menu)
              .tint(AppDesign.ink2)
              .disabled(controller.snapshot.phase.isBusy || controller.preparing)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 50)
          }

          SettingsCard(title: "高度与手感") {
            VStack(alignment: .leading, spacing: 10) {
              HStack(spacing: 12) {
                IconTile(icon: .updown, size: 28)
                Text("键盘高度").foregroundStyle(.primary)
                Spacer()
                Text("\(scalePercent)%")
                  .font(.subheadline)
                  .monospacedDigit()
                  .foregroundStyle(AppDesign.ink2)
              }
              HStack(spacing: 12) {
                Slider(value: $controller.preferences.keyboardScale, in: KeyboardSizing.scaleRange, step: 0.05)
                  .tint(AppDesign.accent)
                  .accessibilityLabel("键盘高度")
                  .accessibilityIdentifier("keyboardHeightSlider")
                Button("重置") {
                  InterfaceFeedback.selectionChanged(enabled: controller.preferences.haptics)
                  controller.preferences.keyboardScale = 1
                }
                .font(.footnote.weight(.medium))
                .foregroundStyle(AppDesign.accent)
                .accessibilityIdentifier("resetKeyboardHeight")
              }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)

            Divider().padding(.leading, 56)

            Toggle(isOn: $controller.preferences.haptics) {
              HStack(spacing: 12) {
                IconTile(icon: .tap, size: 28)
                Text("轻触反馈")
              }
            }
            .tint(AppDesign.accent)
            .padding(.horizontal, 16)
            .frame(minHeight: 50)

            Divider().padding(.leading, 56)

            Toggle(isOn: $controller.preferences.keySound) {
              HStack(spacing: 12) {
                IconTile(icon: .speaker, size: 28)
                Text("按键声音")
              }
            }
            .tint(AppDesign.accent)
            .padding(.horizontal, 16)
            .frame(minHeight: 50)
          }

          SettingsCard(title: "后台运行") {
            Toggle(isOn: $controller.preferences.backgroundKeepAlive) {
              HStack(spacing: 12) {
                IconTile(icon: .pip, size: 28)
                Text("免跳转后台保活")
              }
            }
            .tint(AppDesign.accent)
            .padding(.horizontal, 16)
            .frame(minHeight: 50)
            .accessibilityIdentifier("backgroundKeepAliveToggle")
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
  }
}

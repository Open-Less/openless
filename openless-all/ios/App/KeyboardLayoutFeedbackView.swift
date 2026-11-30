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

  private var translationOutputSummary: String {
    guard let selected = controller.preferences.translationOutputLanguage else {
      return "选择目标语言"
    }
    return translationTargets.first(where: { $0.id == selected })?.title ?? "目标语言已不可用"
  }

  private var translationOutputOptions: [SettingsOptionSelectionView<String?>.Option] {
    var items: [SettingsOptionSelectionView<String?>.Option] = [
      .init(value: nil, title: "选择目标语言", localized: true)
    ]
    if let selected = controller.preferences.translationOutputLanguage,
      !translationTargets.contains(where: { $0.id == selected }) {
      items.append(.init(value: Optional(selected), title: "目标语言已不可用", localized: true))
    }
    for target in translationTargets {
      items.append(.init(value: Optional(target.id), title: target.title, localized: false))
    }
    return items
  }

  private var bodySelectionTextLocalized: Bool {
    guard let selected = controller.preferences.translationOutputLanguage else { return true }
    return !translationTargets.contains(where: { $0.id == selected })
  }

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: "键盘布局与反馈")

      ScrollView {
        VStack(alignment: .leading, spacing: 20) {
          SettingsCard(title: "输入与布局") {
            NavigationLink {
              SettingsOptionSelectionView(
                title: "翻译输出语言",
                caption: translationTargets.isEmpty ? "尚未添加翻译目标语言" : nil,
                options: translationOutputOptions,
                selection: $controller.preferences.translationOutputLanguage,
                hapticsEnabled: controller.preferences.haptics
              )
            } label: {
              HStack(spacing: 12) {
                IconTile(icon: .translate, size: 28)
                Text("翻译输出语言").foregroundStyle(.primary)
                Spacer(minLength: 8)
                Group {
                  if bodySelectionTextLocalized {
                    Text(LocalizedStringKey(translationOutputSummary))
                  } else {
                    Text(verbatim: translationOutputSummary)
                  }
                }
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
            .disabled(controller.styleLibraryActivityBusy)
            .accessibilityIdentifier("keyboardOutputLanguagePicker")

            if controller.snapshot.configuredVoiceCapabilities?.canTranslate != true || translationTargets.isEmpty,
              let onOpenStyles {
              Divider().padding(.leading, 56)
              Button(action: onOpenStyles) {
                HStack(spacing: 12) {
                  Color.clear.frame(width: 28, height: 28)
                  Text("配置翻译").foregroundStyle(AppDesign.accent)
                  Spacer()
                  KubaiIconView(.chevR, size: 15, strokeWidth: 2.1, color: AppDesign.ink3)
                }
                .padding(.horizontal, 16)
                .frame(minHeight: AppDesign.rowMinHeight)
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
            }

            Divider().padding(.leading, 56)

            NavigationLink {
              SettingsOptionSelectionView(
                title: "默认打字布局",
                options: KeyboardLanguage.allCases.map { .init(value: $0, title: $0.title, localized: true) },
                selection: $controller.preferences.language,
                hapticsEnabled: controller.preferences.haptics
              )
            } label: {
              HStack(spacing: 12) {
                IconTile(icon: .globe, size: 28)
                Text("默认打字布局").foregroundStyle(.primary)
                Spacer(minLength: 8)
                Text(LocalizedStringKey(controller.preferences.language.title))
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
            .disabled(controller.snapshot.phase.isBusy || controller.preparing)

            Divider().padding(.leading, 56)

            NavigationLink {
              SettingsOptionSelectionView(
                title: "语音按钮位置",
                options: VoiceButtonPlacement.allCases.map { .init(value: $0, title: $0.title, localized: true) },
                selection: $controller.preferences.voiceButtonPlacement,
                hapticsEnabled: controller.preferences.haptics
              )
            } label: {
              HStack(spacing: 12) {
                IconTile(icon: .mic, size: 28)
                Text("语音按钮位置").foregroundStyle(.primary)
                Spacer(minLength: 8)
                Text(LocalizedStringKey(controller.preferences.voiceButtonPlacement.title))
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
            .accessibilityIdentifier("voiceButtonPlacementPicker")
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
            .frame(minHeight: AppDesign.rowMinHeight)

            Divider().padding(.leading, 56)

            Toggle(isOn: $controller.preferences.keySound) {
              HStack(spacing: 12) {
                IconTile(icon: .speaker, size: 28)
                Text("按键声音")
              }
            }
            .tint(AppDesign.accent)
            .padding(.horizontal, 16)
            .frame(minHeight: AppDesign.rowMinHeight)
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
            .frame(minHeight: AppDesign.rowMinHeight)
            .accessibilityIdentifier("backgroundKeepAliveToggle")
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
  }
}

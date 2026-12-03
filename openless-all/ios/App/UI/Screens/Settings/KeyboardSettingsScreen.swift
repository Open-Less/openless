import OpenLessShared
import SwiftUI
import UIKit

// MARK: - L2 Keyboard Settings Screen

struct KeyboardSettingsScreen: View {
  @ObservedObject var controller: AppController
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  private var activeStyleTitle: String {
    let styles = controller.library.styles
    if let selectedID = KeyboardStyleSelection.load(),
       let match = styles.first(where: { $0.id == selectedID })
    {
      return match.name
    }
    return styles.first?.name ?? "原文"
  }

  private var scaleChanged: Bool {
    abs(controller.preferences.keyboardScale - 1.0) > 0.005
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        // 1:1 DictusEngine Real-Time Keyboard Preview
        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "实时键盘预览")
          DictusKeyboardPreviewCard(
            keyboardScale: controller.preferences.keyboardScale,
            voiceButtonPlacement: controller.preferences.voiceButtonPlacement,
            spaceHold: controller.preferences.spaceHold,
            activeStyleTitle: activeStyleTitle
          )
        }

        // Height Slider with Immediate Reset Button
        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "键盘高度")
          FlatGroupContainer {
            VStack(spacing: 10) {
              HStack {
                Text("高度比例")
                  .font(.body)
                  .foregroundStyle(AppDesign.ink)
                Spacer()
                if scaleChanged {
                  Button("重置") {
                    AppHaptics.selection()
                    withAnimation(AppDesign.Motion.quickSpring) {
                      controller.preferences.keyboardScale = 1.0
                    }
                  }
                  .font(.footnote.weight(.semibold))
                  .foregroundStyle(AppDesign.accent)
                  .padding(.trailing, 8)
                }
                Text("\(Int((controller.preferences.keyboardScale * 100).rounded()))%")
                  .font(.subheadline.monospacedDigit())
                  .foregroundStyle(AppDesign.inkSecondary)
              }

              Slider(
                value: Binding(
                  get: { controller.preferences.keyboardScale },
                  set: { controller.preferences.keyboardScale = $0 }
                ),
                in: KeyboardSizing.scaleRange,
                step: 0.02
              )
              .tint(AppDesign.accent)
            }
            .padding(16)
          }
        }

        // Native Menus for Keyboard Placement & Controls
        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "按键布局")
          FlatGroupContainer {
            HStack {
              Text("语音按钮位置")
                .font(.body)
                .foregroundStyle(AppDesign.ink)
              Spacer()
              Picker("语音按钮位置", selection: $controller.preferences.voiceButtonPlacement) {
                ForEach(VoiceButtonPlacement.allCases, id: \.self) { option in
                  Text(option.title).tag(option)
                }
              }
              .pickerStyle(.menu)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 52)

            FlatRowDivider()

            HStack {
              Text("空格键长按")
                .font(.body)
                .foregroundStyle(AppDesign.ink)
              Spacer()
              Picker("空格键长按", selection: $controller.preferences.spaceHold) {
                ForEach(SpaceHoldAction.allCases, id: \.self) { action in
                  Text(action.title).tag(action)
                }
              }
              .pickerStyle(.menu)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 52)
          }
        }

        // Installation & Trial Navigation
        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "安装与测试")
          FlatGroupContainer {
            Button {
              router.push(.keyboardInstallation)
            } label: {
              HStack {
                Text("键盘安装与权限检查")
                  .font(.body)
                  .foregroundStyle(AppDesign.ink)
                Spacer()
                Text(controller.keyboardExtensionStatus?.hasFullAccess == true ? "已就绪" : "待启用")
                  .font(.subheadline)
                  .foregroundStyle(controller.keyboardExtensionStatus?.hasFullAccess == true ? AppDesign.success : Color.orange)
                KubaiLineIcon(.chevR, size: 13)
                  .foregroundStyle(AppDesign.inkTertiary)
              }
              .padding(.horizontal, 16)
              .frame(minHeight: 52)
              .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            FlatRowDivider()

            Button {
              router.push(.keyboardTrial)
            } label: {
              HStack {
                Text("试用 OpenLess 键盘")
                  .font(.body)
                  .foregroundStyle(AppDesign.ink)
                Spacer()
                KubaiLineIcon(.chevR, size: 13)
                  .foregroundStyle(AppDesign.inkTertiary)
              }
              .padding(.horizontal, 16)
              .frame(minHeight: 52)
              .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("openKeyboardTrial")
          }
        }
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle("键盘设置")
    .navigationBarTitleDisplayMode(.inline)
  }
}

// MARK: - L2 Keyboard Trial Screen

struct KeyboardTrialScreen: View {
  @State private var draft = ""
  @FocusState private var editorFocused: Bool

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 14) {
        RigidCardContainer {
          VStack(alignment: .leading, spacing: 8) {
            HStack {
              Text("输入测试区")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(AppDesign.inkSecondary)
              Spacer()
              if !draft.isEmpty {
                Button("清空") { draft = "" }
                  .font(.footnote.weight(.medium))
                  .foregroundStyle(AppDesign.accent)
              }
            }

            TextEditor(text: $draft)
              .font(.body)
              .foregroundStyle(AppDesign.ink)
              .scrollContentBackground(.hidden)
              .frame(minHeight: 160)
              .focused($editorFocused)
              .accessibilityIdentifier("keyboardTestEditor")
          }
          .padding(AppDesign.Space.card)
        }

        Button {
          editorFocused = true
        } label: {
          Text("唤起键盘试输入")
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(.white)
            .frame(maxWidth: .infinity)
            .frame(height: 46)
            .background(Capsule().fill(AppDesign.accent))
        }
        .buttonStyle(.plain)
      }
      .padding(AppDesign.Space.page)
    }
    .opaqueRouteSurface()
    .navigationTitle("试用键盘")
    .navigationBarTitleDisplayMode(.inline)
    .onAppear {
      editorFocused = true
    }
  }
}

// MARK: - L2 Keyboard Installation Screen

struct KeyboardInstallationScreen: View {
  @ObservedObject var controller: AppController
  @Environment(\.openURL) private var openURL

  private var fullAccessReady: Bool {
    controller.keyboardExtensionStatus?.hasFullAccess == true
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        RigidCardContainer(
          fillColor: fullAccessReady ? AppDesign.success.opacity(0.10) : Color.orange.opacity(0.10),
          strokeColor: fullAccessReady ? AppDesign.success.opacity(0.30) : Color.orange.opacity(0.30)
        ) {
          HStack(spacing: 12) {
            KubaiLineIcon(fullAccessReady ? .checkCircle : .alert, size: 22)
              .foregroundStyle(fullAccessReady ? AppDesign.success : Color.orange)
            VStack(alignment: .leading, spacing: 2) {
              Text(fullAccessReady ? "OpenLess 键盘已就绪" : "需要启用键盘并开启完全访问")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(AppDesign.ink)
              Text(fullAccessReady ? "键盘可正常进行语音输入、词库匹配与样式切换。" : "按下方步骤完成配置后即可使用。")
                .font(.caption)
                .foregroundStyle(AppDesign.inkSecondary)
            }
            Spacer()
          }
          .padding(AppDesign.Space.card)
        }

        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "启用步骤")
          FlatGroupContainer {
            stepRow(number: "1", title: "前往 系统设置 > 通用 > 键盘 > 添加新键盘")
            FlatRowDivider()
            stepRow(number: "2", title: "选择 OpenLess 并添加到键盘列表")
            FlatRowDivider()
            stepRow(number: "3", title: "进入 OpenLess 键盘，打开「允许完全访问」")
          }
        }

        Button {
          if let url = URL(string: UIApplication.openSettingsURLString) {
            openURL(url)
          }
        } label: {
          Text("前往系统设置")
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(.white)
            .frame(maxWidth: .infinity)
            .frame(height: 48)
            .background(Capsule().fill(AppDesign.accent))
        }
        .buttonStyle(.plain)
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle("添加键盘")
    .navigationBarTitleDisplayMode(.inline)
  }

  private func stepRow(number: String, title: String) -> some View {
    HStack(spacing: 12) {
      Text(number)
        .font(.caption.weight(.bold))
        .foregroundStyle(AppDesign.accent)
        .frame(width: 24, height: 24)
        .background(Circle().fill(AppDesign.accentSoft))
      Text(title)
        .font(.subheadline)
        .foregroundStyle(AppDesign.ink)
      Spacer()
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 14)
  }
}

import OpenLessShared
import SwiftUI
import UIKit

struct KeyboardSettingsView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  private var scalePercent: Int {
    Int((controller.preferences.keyboardScale * 100).rounded())
  }

  private var isDefaultScale: Bool {
    abs(controller.preferences.keyboardScale - 1.0) < 0.005
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        DictusKeyboardPreviewCard(
          scale: controller.preferences.keyboardScale,
          placement: controller.preferences.voiceButtonPlacement
        )

        layoutSection
        feedbackSection
        trialSection
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges([.top, .bottom])
    .navigationTitle("键盘设置")
    .navigationBarTitleDisplayMode(.inline)
  }

  private var layoutSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "布局与高度")
      FlatGroupContainer {
        HStack {
          Text("语音按钮位置")
            .font(.subheadline)
            .foregroundStyle(AppDesign.ink)
          Spacer()
          Picker("语音按钮位置", selection: $controller.preferences.voiceButtonPlacement) {
            ForEach(VoiceButtonPlacement.allCases, id: \.self) { placement in
              Text(placement.title).tag(placement)
            }
          }
          .pickerStyle(.menu)
        }
        .padding(.horizontal, 16)
        .frame(height: 50)

        FlatRowDivider()

        VStack(spacing: 8) {
          HStack {
            Text("键盘高度")
              .font(.subheadline)
              .foregroundStyle(AppDesign.ink)
            Spacer()
            // Fixes M16: Reset button appears immediately whenever scale != 100%
            if !isDefaultScale {
              Button("重置") {
                AppHaptics.selection()
                withAnimation(AppDesign.Motion.quickSpring) {
                  controller.preferences.keyboardScale = 1.0
                }
                dialogAPI.showToast("已重置键盘高度为 100%", tone: .info)
              }
              .font(.caption.weight(.semibold))
              .foregroundStyle(AppDesign.accent)
              .padding(.trailing, 8)
            }
            Text("\(scalePercent)%")
              .font(.subheadline.weight(.semibold).monospacedDigit())
              .foregroundStyle(AppDesign.inkSecondary)
          }

          Slider(
            value: $controller.preferences.keyboardScale,
            in: 0.90...1.20,
            step: 0.05
          )
          .tint(AppDesign.accent)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)

        FlatRowDivider()

        HStack {
          Text("长按空格")
            .font(.subheadline)
            .foregroundStyle(AppDesign.ink)
          Spacer()
          Picker("长按空格", selection: $controller.preferences.spaceHold) {
            ForEach(SpaceHoldAction.allCases, id: \.self) { action in
              Text(action.title).tag(action)
            }
          }
          .pickerStyle(.menu)
        }
        .padding(.horizontal, 16)
        .frame(height: 50)
      }
    }
  }

  private var feedbackSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "触感与声音")
      FlatGroupContainer {
        Toggle("轻触反馈", isOn: $controller.preferences.haptics)
          .font(.subheadline)
          .padding(.horizontal, 16)
          .frame(height: 50)

        FlatRowDivider()

        Toggle("按键声音", isOn: $controller.preferences.keySound)
          .font(.subheadline)
          .padding(.horizontal, 16)
          .frame(height: 50)
      }
    }
  }

  private var trialSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "键盘测试")
      FlatGroupContainer {
        Button {
          AppHaptics.selection()
          router.push(.keyboardTrial)
        } label: {
          HStack {
            Text("试用键盘")
              .font(.subheadline.weight(.medium))
              .foregroundStyle(AppDesign.accent)
            Spacer()
            Image(systemName: "chevron.right")
              .font(.caption.weight(.semibold))
              .foregroundStyle(AppDesign.inkTertiary)
          }
          .padding(.horizontal, 16)
          .frame(height: 50)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("openKeyboardTrial")
      }
    }
  }
}

// MARK: - 1:1 DictusEngine Keyboard Live Preview (Iron Law 08)

private struct DictusKeyboardPreviewCard: View {
  let scale: Double
  let placement: VoiceButtonPlacement
  @Environment(\.colorScheme) private var colorScheme

  private var kbBackground: Color {
    colorScheme == .dark ? Color(red: 28 / 255, green: 28 / 255, blue: 30 / 255) : Color(red: 209 / 255, green: 212 / 255, blue: 220 / 255)
  }

  private var keyFill: Color {
    colorScheme == .dark ? Color(red: 58 / 255, green: 58 / 255, blue: 60 / 255) : .white
  }

  private var keyHeight: CGFloat {
    34 * CGFloat(scale)
  }

  private let row1 = ["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P"]
  private let row2 = ["A", "S", "D", "F", "G", "H", "J", "K", "L"]
  private let row3 = ["Z", "X", "C", "V", "B", "N", "M"]

  var body: some View {
    VStack(spacing: 6) {
      // Top toolbar
      HStack(spacing: 8) {
        OpenLessBrandMark(size: 24)
        Spacer()
        HStack(spacing: 4) {
          Text("原文与润色")
            .font(.caption2.weight(.semibold))
          Image(systemName: "chevron.down")
            .font(.system(size: 9, weight: .bold))
        }
        .foregroundStyle(AppDesign.ink)
        .padding(.horizontal, 10)
        .frame(height: 28)
        .background(Capsule().fill(colorScheme == .dark ? Color.white.opacity(0.12) : Color.black.opacity(0.07)))

        if placement == .toolbar {
          Capsule()
            .fill(AppDesign.dictusBlue)
            .frame(width: 48, height: 32)
            .overlay(
              Image(systemName: "mic.fill")
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(.white)
            )
        }
      }
      .padding(.horizontal, 8)
      .padding(.top, 8)

      // Row 1
      HStack(spacing: 4) {
        ForEach(row1, id: \.self) { key in keyCap(key) }
      }
      // Row 2
      HStack(spacing: 4) {
        ForEach(row2, id: \.self) { key in keyCap(key) }
      }
      .padding(.horizontal, 14)
      // Row 3
      HStack(spacing: 4) {
        iconKey("shift", width: 34)
        ForEach(row3, id: \.self) { key in keyCap(key) }
        iconKey("delete.left", width: 34)
      }
      // Row 4
      HStack(spacing: 5) {
        textKey("123", width: 42)
        iconKey("globe", width: 34)
        textKey("空格", width: nil)
        if placement == .bottomRight {
          RoundedRectangle(cornerRadius: 9, style: .continuous)
            .fill(AppDesign.dictusBlue)
            .frame(width: 48, height: keyHeight)
            .overlay(
              Image(systemName: "mic.fill")
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(.white)
            )
        }
        textKey("换行", width: 54)
      }
      .padding(.bottom, 8)
    }
    .padding(.horizontal, 6)
    .background(RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous).fill(kbBackground))
    .overlay(RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous).strokeBorder(AppDesign.cardBorder, lineWidth: 0.5))
    .animation(AppDesign.Motion.quickSpring, value: scale)
    .animation(AppDesign.Motion.quickSpring, value: placement)
  }

  private func keyCap(_ label: String) -> some View {
    Text(label)
      .font(.system(size: 14, weight: .regular))
      .foregroundStyle(AppDesign.ink)
      .frame(maxWidth: .infinity)
      .frame(height: keyHeight)
      .background(RoundedRectangle(cornerRadius: 9, style: .continuous).fill(keyFill))
  }

  private func textKey(_ label: String, width: CGFloat?) -> some View {
    Text(label)
      .font(.system(size: 12, weight: .medium))
      .foregroundStyle(AppDesign.ink)
      .frame(maxWidth: width == nil ? .infinity : nil)
      .frame(width: width, height: keyHeight)
      .background(RoundedRectangle(cornerRadius: 9, style: .continuous).fill(keyFill))
  }

  private func iconKey(_ name: String, width: CGFloat) -> some View {
    Image(systemName: name)
      .font(.system(size: 13, weight: .medium))
      .foregroundStyle(AppDesign.ink)
      .frame(width: width, height: keyHeight)
      .background(RoundedRectangle(cornerRadius: 9, style: .continuous).fill(keyFill))
  }
}

// MARK: - Keyboard Trial View (Supports OpenLessUITests)

struct KeyboardTrialView: View {
  @State private var text = ""
  @FocusState private var focused: Bool

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      Text("点击下方输入区并切换至 OpenLess 键盘测试打字与语音输入。")
        .font(.footnote)
        .foregroundStyle(AppDesign.inkSecondary)

      TextEditor(text: $text)
        .font(.body)
        .foregroundStyle(AppDesign.ink)
        .scrollContentBackground(.hidden)
        .padding(12)
        .frame(minHeight: 180)
        .background(RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous).fill(AppDesign.surface))
        .overlay(RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous).strokeBorder(AppDesign.cardBorder, lineWidth: 0.5))
        .focused($focused)
        .accessibilityIdentifier("keyboardTestEditor")

      Spacer()
    }
    .padding(AppDesign.Space.page)
    .navigationTitle("试用键盘")
    .navigationBarTitleDisplayMode(.inline)
    .onAppear { focused = true }
  }
}

// MARK: - Keyboard Installation Guide (3-Step Checklist)

struct KeyboardInstallationView: View {
  @ObservedObject var controller: AppController

  private var hasAddedKeyboard: Bool {
    controller.keyboardExtensionStatus != nil
  }

  private var hasFullAccess: Bool {
    controller.groupAvailable
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        VStack(alignment: .leading, spacing: 8) {
          OpenLessBrandMark(size: 48)
          Text("添加 OpenLess 键盘")
            .font(.title2.weight(.bold))
            .foregroundStyle(AppDesign.ink)
          Text("完成以下三步，即可在任意应用中随时使用语音与拼音输入。")
            .font(.subheadline)
            .foregroundStyle(AppDesign.inkSecondary)
        }

        FlatGroupContainer {
          stepRow(number: 1, title: "添加键盘", detail: "前往系统设置 → 键盘 → 开启 OpenLess", done: hasAddedKeyboard)
          FlatRowDivider(leadingInset: 54)
          stepRow(number: 2, title: "允许完全访问", detail: "用于语音采集、词典共享与润色风格同步", done: hasFullAccess)
          FlatRowDivider(leadingInset: 54)
          stepRow(number: 3, title: "切换至 OpenLess", detail: "在输入框中轻点地球图标切换到 OpenLess 键盘", done: hasAddedKeyboard && hasFullAccess)
        }

        Button {
          AppHaptics.selection()
          if let url = URL(string: UIApplication.openSettingsURLString) {
            UIApplication.shared.open(url)
          }
        } label: {
          Text("打开系统设置")
            .font(.callout.weight(.semibold))
            .foregroundStyle(.white)
            .frame(maxWidth: .infinity)
            .frame(height: 52)
            .background(RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous).fill(AppDesign.accent))
        }
        .buttonStyle(.plain)
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges([.top, .bottom])
    .navigationTitle("添加键盘")
    .navigationBarTitleDisplayMode(.inline)
  }

  private func stepRow(number: Int, title: String, detail: String, done: Bool) -> some View {
    HStack(spacing: 12) {
      ZStack {
        Circle()
          .fill(done ? AppDesign.success : AppDesign.accentSoft)
          .frame(width: 28, height: 28)
        if done {
          Image(systemName: "checkmark")
            .font(.caption.weight(.bold))
            .foregroundStyle(.white)
        } else {
          Text("\(number)")
            .font(.caption.weight(.bold))
            .foregroundStyle(AppDesign.accent)
        }
      }
      VStack(alignment: .leading, spacing: 2) {
        Text(title)
          .font(.subheadline.weight(.semibold))
          .foregroundStyle(AppDesign.ink)
        Text(detail)
          .font(.caption)
          .foregroundStyle(AppDesign.inkSecondary)
      }
      Spacer()
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 14)
  }
}

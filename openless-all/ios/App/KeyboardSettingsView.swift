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

  private var activeStyleTitle: String {
    guard let caps = controller.keyboardVoiceCapabilities,
          let activeID = caps.activeStyleID,
          let option = (caps.styleCatalog ?? caps.styles).first(where: { $0.id == activeID }) else {
      return "原文"
    }
    return option.title
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        DictusKeyboardPreviewCard(
          scale: controller.preferences.keyboardScale,
          placement: controller.preferences.voiceButtonPlacement,
          language: controller.preferences.language,
          interfaceLanguage: controller.interfacePreferences.language,
          activeModeTitle: activeStyleTitle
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
    .navigationBarTitleDisplayMode(.large)
  }

  private var layoutSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "布局与高度")
      FlatGroupContainer {
        Button {
          AppHaptics.selection()
          let items = VoiceButtonPlacement.allCases.map { placement in
            DialogAPI.OriginMenuItem(
              title: LocalizedStringKey(placement.title),
              isSelected: controller.preferences.voiceButtonPlacement == placement
            ) {
              controller.preferences.voiceButtonPlacement = placement
            }
          }
          dialogAPI.presentOriginMenu(anchorID: "keyboard.placement", width: 204, items: items)
        } label: {
          HStack {
            Text("语音按钮位置")
              .font(.subheadline)
              .foregroundStyle(AppDesign.ink)
            Spacer()
            Text(LocalizedStringKey(controller.preferences.voiceButtonPlacement.title))
              .font(.subheadline.weight(.medium))
              .foregroundStyle(AppDesign.accent)
            Image(systemName: "chevron.up.chevron.down")
              .font(.caption.weight(.semibold))
              .foregroundStyle(AppDesign.inkTertiary)
          }
          .padding(.horizontal, 16)
          .frame(height: 50)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .originMenuAnchor("keyboard.placement", dialogAPI: dialogAPI)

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
              .accessibilityIdentifier("resetKeyboardHeight")
            }
            Text("\(scalePercent)%")
              .font(.subheadline.weight(.semibold).monospacedDigit())
              .foregroundStyle(AppDesign.inkSecondary)
          }

          Slider(
            value: $controller.preferences.keyboardScale,
            in: 0.90...1.20,
            step: 0.10
          )
          .tint(AppDesign.accent)
          .accessibilityIdentifier("keyboardHeightSlider")
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)

        FlatRowDivider()

        Button {
          AppHaptics.selection()
          let items = SpaceHoldAction.allCases.map { action in
            DialogAPI.OriginMenuItem(
              title: LocalizedStringKey(action.title),
              isSelected: controller.preferences.spaceHold == action
            ) {
              controller.preferences.spaceHold = action
            }
          }
          dialogAPI.presentOriginMenu(anchorID: "keyboard.spaceHold", width: 204, items: items)
        } label: {
          HStack {
            Text("长按空格")
              .font(.subheadline)
              .foregroundStyle(AppDesign.ink)
            Spacer()
            Text(LocalizedStringKey(controller.preferences.spaceHold.title))
              .font(.subheadline.weight(.medium))
              .foregroundStyle(AppDesign.accent)
            Image(systemName: "chevron.up.chevron.down")
              .font(.caption.weight(.semibold))
              .foregroundStyle(AppDesign.inkTertiary)
          }
          .padding(.horizontal, 16)
          .frame(height: 50)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .originMenuAnchor("keyboard.spaceHold", dialogAPI: dialogAPI)
        .accessibilityIdentifier("spaceHoldPicker")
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

// MARK: - 1:1 DictusEngine Keyboard Live Preview (Uses Shared Keyboard Layout & Theme Sources)

struct DictusKeyboardPreviewCard: View {
  let scale: Double
  let placement: VoiceButtonPlacement
  var language: KeyboardLanguage = .chinese
  var interfaceLanguage: InterfaceLanguage = .system
  var activeModeTitle: String = "原文"
  var compact = false
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var traitCollection: UITraitCollection {
    UITraitCollection(userInterfaceStyle: colorScheme == .dark ? .dark : .light)
  }

  private var theme: DictusTheme {
    DictusTheme.current(for: traitCollection)
  }

  private var localizer: InterfaceLocalizer {
    InterfaceLocalizer(language: interfaceLanguage)
  }

  private var kbDefinition: DictusKeyboardDefinition {
    OpenLessKeyboardLayouts.build(
      language: language,
      needsGlobe: false,
      voiceButtonPlacement: placement,
      localizer: localizer
    )
  }

  private var kbBackground: Color {
    colorScheme == .dark
      ? Color(red: 28 / 255, green: 28 / 255, blue: 30 / 255)
      : Color(red: 209 / 255, green: 212 / 255, blue: 220 / 255)
  }

  private var toolbarGlassFill: Color {
    colorScheme == .dark
      ? Color(red: 58 / 255, green: 58 / 255, blue: 60 / 255).opacity(0.92)
      : Color.white.opacity(0.88)
  }

  private var scaleFactor: CGFloat {
    let traits = traitCollection
    let base = max(1, DictusKeyboardHeightProvider.height(for: .current, traitCollection: traits, scale: 1.0))
    let scaled = DictusKeyboardHeightProvider.height(for: .current, traitCollection: traits, scale: scale)
    return scaled / base
  }

  private var keyHeight: CGFloat {
    (compact ? 19.5 : 33.5) * scaleFactor
  }

  private var cornerRadius: CGFloat {
    let base = theme.keyCornerRadius
    return compact ? min(5.5, base * 0.55) : min(10.0, base * 0.90)
  }

  private var keySpacing: CGFloat { compact ? 2.5 : 4 }
  private var keyColorRegular: Color { Color(uiColor: theme.regularKeyColor) }
  private var keyColorSpecial: Color { Color(uiColor: theme.specialKeyColor) }
  private var keyTextColor: Color { Color(uiColor: theme.textColor) }
  private var keyShadow: Color { Color(uiColor: theme.keyShadowColor) }

  var body: some View {
    let definition = kbDefinition
    let rows = definition.layout.normal
    VStack(spacing: compact ? 3.5 : 6) {
      previewToolbar

      ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
        previewRow(row)
      }
    }
    .padding(compact ? 5 : 7)
    .background(kbBackground, in: RoundedRectangle(cornerRadius: compact ? 15 : 22, style: .continuous))
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion), value: scale)
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion), value: placement)
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion), value: language)
    .accessibilityHidden(true)
  }

  private var previewToolbar: some View {
    HStack(spacing: compact ? 5 : 8) {
      Image(systemName: "doc.on.clipboard")
        .font(.system(size: compact ? 9 : 13, weight: .semibold))
        .foregroundStyle(keyTextColor)
        .frame(width: compact ? 20 : 34, height: compact ? 20 : 34)
        .background(toolbarGlassFill, in: Circle())

      Spacer(minLength: 4)

      HStack(spacing: compact ? 3 : 4) {
        Image(systemName: activeModeTitle == localizer.text("原文") ? "text.quote" : "sparkles")
        Text(verbatim: activeModeTitle)
          .lineLimit(1)
        Image(systemName: "chevron.down")
      }
      .font(.system(size: compact ? 8.5 : 12, weight: .semibold))
      .foregroundStyle(keyTextColor)
      .padding(.horizontal, compact ? 6 : 10)
      .frame(height: compact ? 20 : 32)
      .background(toolbarGlassFill, in: Capsule())

      if placement == .toolbar {
        ZStack {
          Capsule()
            .strokeBorder(AppDesign.dictusBlue.opacity(0.45), lineWidth: compact ? 1.2 : 1.8)
            .frame(width: compact ? 34 : 60, height: compact ? 22 : 40)
          Capsule()
            .fill(AppDesign.dictusBlue)
            .frame(width: compact ? 29 : 52, height: compact ? 17 : 33)
          Image(systemName: "mic.fill")
            .font(.system(size: compact ? 8.5 : 14, weight: .semibold))
            .foregroundStyle(.white)
        }
      }
    }
    .padding(.horizontal, compact ? 2 : 5)
    .frame(height: compact ? 24 : 42)
  }

  private func previewRow(_ row: [DictusKeyDefinition]) -> some View {
    GeometryReader { geo in
      let nonSpacerSpacing = keySpacing * CGFloat(max(0, row.count - 1))
      let totalUnits = max(1, row.reduce(0) { $0 + $1.size.width })
      let unitW = max(1, (geo.size.width - nonSpacerSpacing) / totalUnits)

      HStack(spacing: keySpacing) {
        ForEach(Array(row.enumerated()), id: \.offset) { _, key in
          let w = max(1, unitW * key.size.width)
          previewKey(key, width: w)
        }
      }
    }
    .frame(height: keyHeight)
  }

  @ViewBuilder
  private func previewKey(_ key: DictusKeyDefinition, width: CGFloat) -> some View {
    switch key.type {
    case .spacer:
      Color.clear.frame(width: width, height: keyHeight)
    case .input(let label, _):
      keyCell(width: width, fill: keyColorRegular) {
        Text(verbatim: label)
          .font(.system(size: compact ? 10 : 16))
          .foregroundStyle(keyTextColor)
      }
    case .shift:
      keyCell(width: width, fill: keyColorSpecial) {
        Image(systemName: "shift")
          .font(.system(size: compact ? 9 : 14, weight: .medium))
          .foregroundStyle(keyTextColor)
      }
    case .backspace:
      keyCell(width: width, fill: keyColorSpecial) {
        Image(systemName: "delete.left")
          .font(.system(size: compact ? 9 : 14, weight: .medium))
          .foregroundStyle(keyTextColor)
      }
    case .symbols:
      keyCell(width: width, fill: keyColorSpecial) {
        Text("123")
          .font(.system(size: compact ? 8.5 : 13, weight: .medium))
          .foregroundStyle(keyTextColor)
      }
    case .keyboard:
      keyCell(width: width, fill: keyColorSpecial) {
        Image(systemName: "globe")
          .font(.system(size: compact ? 9 : 13, weight: .medium))
          .foregroundStyle(keyTextColor)
      }
    case .languageSwitch(let label):
      keyCell(width: width, fill: keyColorSpecial) {
        Text(verbatim: label)
          .font(.system(size: compact ? 8.5 : 13, weight: .medium))
          .foregroundStyle(keyTextColor)
      }
    case .spacebar(let name):
      keyCell(width: width, fill: keyColorRegular) {
        Text(verbatim: name)
          .font(.system(size: compact ? 8.5 : 13, weight: .regular))
          .foregroundStyle(keyTextColor)
      }
    case .voiceMic:
      keyCell(width: width, fill: AppDesign.dictusBlue) {
        Image(systemName: "mic.fill")
          .font(.system(size: compact ? 9 : 14, weight: .semibold))
          .foregroundStyle(.white)
      }
    case .returnkey(let name):
      keyCell(width: width, fill: keyColorSpecial) {
        Text(verbatim: name)
          .font(.system(size: compact ? 8.5 : 13, weight: .medium))
          .foregroundStyle(keyTextColor)
          .lineLimit(1)
          .minimumScaleFactor(0.7)
      }
    case .shiftSymbols:
      keyCell(width: width, fill: keyColorSpecial) {
        Text("#+=")
          .font(.system(size: compact ? 8.5 : 13, weight: .medium))
          .foregroundStyle(keyTextColor)
      }
    }
  }

  private func keyCell<Label: View>(width: CGFloat, fill: Color, @ViewBuilder label: () -> Label) -> some View {
    label()
      .frame(width: width, height: keyHeight)
      .background(
        RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
          .fill(fill)
          .shadow(color: keyShadow, radius: 0, y: 1)
      )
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

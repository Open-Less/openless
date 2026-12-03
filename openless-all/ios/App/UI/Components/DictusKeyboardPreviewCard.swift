import OpenLessShared
import SwiftUI

// MARK: - 1:1 OpenLess (DictusEngine) Keyboard Live Preview Card

/// Faithful 1:1 Swift live preview matching `Keyboard/DictusEngine/` proportions,
/// toolbar layout, style pill, `#3D7EFF` mic halo trigger, keycaps, and real-time height scale.
struct DictusKeyboardPreviewCard: View {
  let keyboardScale: Double
  let voiceButtonPlacement: VoiceButtonPlacement
  let spaceHold: SpaceHoldAction
  var activeStyleTitle: String = "原文轻度润色"

  @Environment(\.colorScheme) private var colorScheme

  private var validScale: Double {
    KeyboardSizing.validScale(keyboardScale)
  }

  private var keyRowsHeight: CGFloat {
    // Scaled proportional to real KeyboardSizing.defaultBodyHeight (208pt)
    CGFloat(158.0 * validScale)
  }

  private var trayBackground: Color {
    colorScheme == .dark
      ? Color(red: 24 / 255, green: 24 / 255, blue: 26 / 255)
      : Color(red: 210 / 255, green: 214 / 255, blue: 223 / 255)
  }

  private var keyFill: Color {
    colorScheme == .dark
      ? Color(red: 66 / 255, green: 66 / 255, blue: 70 / 255)
      : Color.white
  }

  private var modifierKeyFill: Color {
    colorScheme == .dark
      ? Color(red: 44 / 255, green: 44 / 255, blue: 48 / 255)
      : Color(red: 179 / 255, green: 185 / 255, blue: 196 / 255)
  }

  private var keyShadow: Color {
    colorScheme == .dark ? .clear : Color.black.opacity(0.22)
  }

  var body: some View {
    VStack(spacing: 0) {
      // Dictus Toolbar Strip
      HStack(spacing: 8) {
        HStack(spacing: 5) {
          KubaiLineIcon(.sparkles, size: 12, strokeWidth: 2.0)
            .foregroundStyle(AppDesign.accent)
          Text(activeStyleTitle)
            .font(.system(size: 12, weight: .semibold))
            .foregroundStyle(AppDesign.ink)
            .lineLimit(1)
        }
        .padding(.horizontal, 10)
        .frame(height: 28)
        .background(Capsule().fill(keyFill))
        .shadow(color: keyShadow.opacity(0.35), radius: 1, x: 0, y: 1)

        KubaiLineIcon(.translate, size: 14, strokeWidth: 1.9)
          .foregroundStyle(AppDesign.inkSecondary)
          .frame(width: 28, height: 28)
          .background(Circle().fill(keyFill))

        Spacer(minLength: 4)

        if voiceButtonPlacement == .toolbar {
          toolbarMicButton
        }
      }
      .padding(.horizontal, 8)
      .frame(height: 40)

      // QWERTY 4-Row Key Grid
      VStack(spacing: 6) {
        letterRow(["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P"])

        letterRow(["A", "S", "D", "F", "G", "H", "J", "K", "L"])
          .padding(.horizontal, 14)

        HStack(spacing: 5) {
          modifierKey(symbol: "shift", width: 38)
          ForEach(["Z", "X", "C", "V", "B", "N", "M"], id: \.self) { ch in
            letterKey(ch)
          }
          modifierKey(symbol: "delete.left", width: 38)
        }

        // Bottom Space + Globe + Optional Bottom-Right Mic + Return Row
        HStack(spacing: 5) {
          textModifierKey("123", width: 38)
          modifierKey(symbol: "globe", width: 34)

          RoundedRectangle(cornerRadius: 6, style: .continuous)
            .fill(keyFill)
            .shadow(color: keyShadow, radius: 0, x: 0, y: 1)
            .overlay(
              HStack(spacing: 4) {
                if spaceHold == .recording {
                  KubaiLineIcon(.mic, size: 11, strokeWidth: 2.0)
                    .foregroundStyle(AppDesign.dictusBlue)
                }
                Text(spaceHold == .recording ? "OpenLess · 按住说话" : "OpenLess")
                  .font(.system(size: 11.5, weight: .medium))
                  .foregroundStyle(AppDesign.inkSecondary)
              }
            )

          if voiceButtonPlacement == .bottomRight {
            ZStack {
              RoundedRectangle(cornerRadius: 6, style: .continuous)
                .fill(AppDesign.dictusBlue)
              KubaiLineIcon(.mic, size: 14, strokeWidth: 2.1)
                .foregroundStyle(.white)
            }
            .frame(width: 36)
          }

          RoundedRectangle(cornerRadius: 6, style: .continuous)
            .fill(AppDesign.dictusBlue)
            .overlay(
              Text("换行")
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(.white)
            )
            .frame(width: voiceButtonPlacement == .bottomRight ? 54 : 68)
        }
      }
      .padding(.horizontal, 5)
      .padding(.bottom, 7)
      .frame(height: keyRowsHeight)
    }
    .background(trayBackground)
    .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
    .overlay(
      RoundedRectangle(cornerRadius: 18, style: .continuous)
        .strokeBorder(AppDesign.cardBorder, lineWidth: 0.75)
    )
    .animation(AppDesign.Motion.quickSpring, value: validScale)
    .animation(AppDesign.Motion.quickSpring, value: voiceButtonPlacement)
    .animation(AppDesign.Motion.quickSpring, value: spaceHold)
  }

  private var toolbarMicButton: some View {
    ZStack {
      Capsule()
        .fill(AppDesign.dictusBlue.opacity(0.18))
        .frame(width: 44, height: 30)
      Capsule()
        .fill(AppDesign.dictusBlue)
        .frame(width: 38, height: 24)
      KubaiLineIcon(.mic, size: 12, strokeWidth: 2.1)
        .foregroundStyle(.white)
    }
  }

  private func letterRow(_ keys: [String]) -> some View {
    HStack(spacing: 5) {
      ForEach(keys, id: \.self) { ch in
        letterKey(ch)
      }
    }
  }

  private func letterKey(_ title: String) -> some View {
    RoundedRectangle(cornerRadius: 6, style: .continuous)
      .fill(keyFill)
      .shadow(color: keyShadow, radius: 0, x: 0, y: 1)
      .overlay(
        Text(title)
          .font(.system(size: 15, weight: .regular))
          .foregroundStyle(AppDesign.ink)
      )
      .frame(maxWidth: .infinity, maxHeight: .infinity)
  }

  private func modifierKey(symbol: String, width: CGFloat) -> some View {
    RoundedRectangle(cornerRadius: 6, style: .continuous)
      .fill(modifierKeyFill)
      .shadow(color: keyShadow, radius: 0, x: 0, y: 1)
      .overlay(
        Image(systemName: symbol)
          .font(.system(size: 13, weight: .medium))
          .foregroundStyle(AppDesign.ink)
      )
      .frame(width: width)
      .frame(maxHeight: .infinity)
  }

  private func textModifierKey(_ label: String, width: CGFloat) -> some View {
    RoundedRectangle(cornerRadius: 6, style: .continuous)
      .fill(modifierKeyFill)
      .shadow(color: keyShadow, radius: 0, x: 0, y: 1)
      .overlay(
        Text(label)
          .font(.system(size: 12, weight: .medium))
          .foregroundStyle(AppDesign.ink)
      )
      .frame(width: width)
      .frame(maxHeight: .infinity)
  }
}

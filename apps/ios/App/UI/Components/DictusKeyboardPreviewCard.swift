import OpenLessShared
import SwiftUI

// MARK: - 1:1 OpenLess (Dictus) Keyboard Live Preview Card

/// Faithful 1:1 Swift live preview directly powered by `PlatformShared/SharedKeyboardModels.swift`
/// (`OpenLessKeyboardLayouts`, `KeyPlaneGeometry`, `KeyboardThemeColors`, `DictusVoiceCapsuleButton`).
/// Mirrors the real `OpenLessKeyboard` extension's toolbar, style capsule, 56×36pt Dictus blue mic,
/// 4-row dynamic layout, corner radii, light/dark palettes, and 4-step height scale in real time.
struct DictusKeyboardPreviewCard: View {
  enum PreviewRenderMode: Equatable {
    case compactCard
    case actualSize
  }

  let heightScale: KeyboardHeightScale
  let voiceButtonPlacement: VoiceButtonPlacement
  let longPressSpaceRecords: Bool
  var language: KeyboardLanguage = .chinese
  var activeStyleTitle: String = "轻度润色"
  var localizer: InterfaceLocalizer = InterfaceLocalizer()
  var renderMode: PreviewRenderMode = .compactCard

  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.adaptiveWindow) private var adaptiveWindow

  private var isActualSize: Bool {
    renderMode == .actualSize
  }

  private var themeColors: KeyboardThemeColors {
    KeyboardThemeColors.resolved(isDark: colorScheme == .dark)
  }

  private var referenceWindowSize: CGSize {
    if adaptiveWindow.windowSize.width > 0, adaptiveWindow.windowSize.height > 0 {
      return adaptiveWindow.windowSize
    }
    return CGSize(width: 393, height: 852)
  }

  private var geometry: KeyPlaneGeometry {
    if isActualSize {
      let size = referenceWindowSize
      return KeyPlaneGeometry.resolved(
        screenSize: size,
        isPad: UIDevice.current.userInterfaceIdiom == .pad,
        isLandscape: size.width > size.height
      )
    }
    return KeyPlaneGeometry.resolved(
      screenSize: CGSize(width: 393, height: 852),
      isPad: false,
      isLandscape: false
    )
  }

  private var layout: KeyboardLayoutDefinition {
    let needsGlobe: Bool
    if isActualSize {
      let size = referenceWindowSize
      needsGlobe = max(size.width, size.height) < 812
    } else {
      needsGlobe = true
    }
    return OpenLessKeyboardLayouts.build(
      language: language,
      needsGlobe: needsGlobe,
      voiceButtonPlacement: voiceButtonPlacement,
      localizer: localizer
    )
  }

  private var previewKeyPlaneHeight: CGFloat {
    if isActualSize {
      return geometry.scaledKeyPlaneHeight(scale: heightScale)
    }
    // Proportional preview scale (~0.76x of full phone width inside a 16pt-inset card)
    return (geometry.scaledKeyPlaneHeight(scale: heightScale) * 0.76).rounded()
  }

  private var keyCornerRadius: CGFloat {
    if isActualSize {
      return geometry.keyCornerRadius
    }
    return max(6, (geometry.keyCornerRadius * 0.76).rounded())
  }

  private var toolbarHeight: CGFloat {
    isActualSize ? KeyPlaneGeometry.toolbarHeight : 44
  }

  var body: some View {
    let content = VStack(spacing: 0) {
      toolbarStrip
      keyPlaneGrid
    }
    .background(Color(uiColor: themeColors.surfaceBackground))

    Group {
      if isActualSize {
        content
          .overlay(alignment: .top) {
            Rectangle()
              .fill(AppDesign.cardBorder)
              .frame(height: 0.5)
          }
          .overlay(alignment: .bottom) {
            Rectangle()
              .fill(AppDesign.cardBorder)
              .frame(height: 0.5)
          }
      } else {
        content
          .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
          .overlay(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
              .strokeBorder(AppDesign.cardBorder, lineWidth: 0.75)
          )
      }
    }
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion), value: heightScale)
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion), value: voiceButtonPlacement)
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion), value: longPressSpaceRecords)
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion), value: language)
    .accessibilityElement(children: .ignore)
    .accessibilityLabel("OpenLess 键盘预览")
  }

  // MARK: - 52pt Dictus Toolbar Strip

  private var toolbarStrip: some View {
    HStack(spacing: isActualSize ? 6 : 8) {
      if isActualSize {
        Image(systemName: "doc.on.clipboard")
          .font(.system(size: 15, weight: .medium))
          .foregroundStyle(Color(uiColor: themeColors.text))
          .frame(width: 36, height: 36)
          .background(Capsule().fill(Color(uiColor: themeColors.regularKey)))

        Spacer(minLength: 4)

        HStack(spacing: 5) {
          Image(systemName: "sparkles")
            .font(.system(size: 12, weight: .semibold))
            .foregroundStyle(.secondary)
          Text(activeStyleTitle)
            .font(.system(size: 13, weight: .medium))
            .foregroundStyle(Color(uiColor: themeColors.text))
            .lineLimit(1)
          Image(systemName: "chevron.up.chevron.down")
            .font(.system(size: 9, weight: .semibold))
            .foregroundStyle(.secondary)
        }
        .padding(.horizontal, 11)
        .frame(height: 36)
        .background(Capsule().fill(Color(uiColor: themeColors.regularKey)))

        if voiceButtonPlacement == .toolbar {
          previewVoiceCapsule(width: 56, height: 36, iconSize: 16)
        }
      } else {
        HStack(spacing: 5) {
          KubaiLineIcon(.sparkles, size: 12, strokeWidth: 2.0)
            .foregroundStyle(KeyboardThemeColors.voicePrimaryColor)
          Text(activeStyleTitle)
            .font(.system(size: 12, weight: .semibold))
            .foregroundStyle(Color(uiColor: themeColors.text))
            .lineLimit(1)
        }
        .padding(.horizontal, 10)
        .frame(height: 28)
        .background(Capsule().fill(Color(uiColor: themeColors.regularKey)))

        KubaiLineIcon(.translate, size: 13, strokeWidth: 1.9)
          .foregroundStyle(AppDesign.inkSecondary)
          .frame(width: 28, height: 28)
          .background(Circle().fill(Color(uiColor: themeColors.regularKey)))

        Spacer(minLength: 4)

        if voiceButtonPlacement == .toolbar {
          previewVoiceCapsule(width: 46, height: 30, iconSize: 13.5)
        }
      }
    }
    .padding(.horizontal, isActualSize ? 10 : 8)
    .frame(height: toolbarHeight)
  }

  private func previewVoiceCapsule(width: CGFloat, height: CGFloat, iconSize: CGFloat) -> some View {
    Capsule()
      .fill(KeyboardThemeColors.voiceCapsuleGradient)
      .frame(width: width, height: height)
      .overlay {
        Image(systemName: "mic.fill")
          .font(.system(size: iconSize, weight: .semibold))
          .foregroundStyle(.white)
      }
  }

  private func stableKeyID(_ keyDef: KeyDefinition, rowIdx: Int, colIdx: Int) -> String {
    switch keyDef.type {
    case .input(let char, _): return "in:\(rowIdx):\(char):\(colIdx)"
    case .shift: return "shift:\(rowIdx)"
    case .backspace: return "backspace:\(rowIdx)"
    case .globe: return "globe:\(rowIdx)"
    case .symbols: return "symbols:\(rowIdx)"
    case .shiftSymbols: return "shiftSymbols:\(rowIdx)"
    case .languageSwitch: return "langSwitch:\(rowIdx)"
    case .spacebar: return "spacebar:\(rowIdx)"
    case .voiceMic: return "voiceMic:\(rowIdx)"
    case .returnKey: return "returnKey:\(rowIdx)"
    case .spacer: return "spacer:\(rowIdx):\(colIdx)"
    }
  }

  // MARK: - 4-Row Key Grid Driven Directly by OpenLessKeyboardLayouts

  private var keyPlaneGrid: some View {
    let rows = layout.rows(for: .shifted)
    let rowSpacing: CGFloat = isActualSize ? max(8, (geometry.rowPitch - geometry.keyHeight).rounded()) : 5
    let keyGap: CGFloat = isActualSize ? KeyPlaneGeometry.keyGap : 4.5
    let horizontalInset: CGFloat = isActualSize ? geometry.sideInset : 5
    let bottomInset: CGFloat = isActualSize ? max(4, geometry.bottomInset) : 7
    let topInset: CGFloat = isActualSize ? 4 : 0

    return VStack(spacing: rowSpacing) {
      ForEach(Array(rows.enumerated()), id: \.offset) { rowIdx, row in
        GeometryReader { proxy in
          let totalUnits = row.reduce(CGFloat(0)) { $0 + $1.widthUnits }
          let visibleCount = row.filter { $0.type != .spacer }.count
          let totalGaps = keyGap * CGFloat(max(0, visibleCount - 1))
          let usableWidth = max(0, proxy.size.width - totalGaps)

          HStack(spacing: 0) {
            ForEach(Array(row.enumerated()), id: \.offset) { idx, keyDef in
              let fraction = totalUnits > 0 ? (keyDef.widthUnits / totalUnits) : 0
              if keyDef.type == .spacer {
                Color.clear
                  .frame(width: proxy.size.width * fraction)
                  .id(stableKeyID(keyDef, rowIdx: rowIdx, colIdx: idx))
              } else {
                let isLastVisible = row[(idx + 1)...].allSatisfy { $0.type == .spacer }
                keyCapView(for: keyDef)
                  .frame(width: max(12, usableWidth * fraction), height: proxy.size.height)
                  .padding(.trailing, isLastVisible ? 0 : keyGap)
                  .id(stableKeyID(keyDef, rowIdx: rowIdx, colIdx: idx))
              }
            }
          }
        }
      }
    }
    .padding(.horizontal, horizontalInset)
    .padding(.top, topInset)
    .padding(.bottom, bottomInset)
    .frame(height: previewKeyPlaneHeight)
  }

  @ViewBuilder
  private func keyCapView(for keyDef: KeyDefinition) -> some View {
    let shape = RoundedRectangle(cornerRadius: keyCornerRadius, style: .continuous)
    let charFontSize: CGFloat = isActualSize ? 21 : 14.5
    let symbolFontSize: CGFloat = isActualSize ? 17 : 12.5
    let modFontSize: CGFloat = isActualSize ? 15 : 11.5
    switch keyDef.type {
    case .input(let char, _):
      shape
        .fill(Color(uiColor: themeColors.regularKey))
        .overlay(
          shape.strokeBorder(Color(uiColor: themeColors.keyShadow).opacity(0.28), lineWidth: 0.5)
        )
        .overlay(
          Text(char)
            .font(.system(size: charFontSize, weight: .regular))
            .foregroundStyle(Color(uiColor: themeColors.text))
        )

    case .shift:
      modifierKeyCap(shape: shape) {
        Image(systemName: "shift")
          .font(.system(size: symbolFontSize, weight: .medium))
      }

    case .backspace:
      modifierKeyCap(shape: shape) {
        Image(systemName: "delete.left")
          .font(.system(size: symbolFontSize, weight: .medium))
      }

    case .globe:
      modifierKeyCap(shape: shape) {
        Image(systemName: "globe")
          .font(.system(size: symbolFontSize, weight: .medium))
      }

    case .symbols, .shiftSymbols:
      modifierKeyCap(shape: shape) {
        Text(keyDef.displayTitle(for: .normal) ?? "123")
          .font(.system(size: modFontSize, weight: .medium))
      }

    case .languageSwitch(let label):
      modifierKeyCap(shape: shape) {
        Text(label)
          .font(.system(size: modFontSize, weight: .semibold))
      }

    case .spacebar(let title):
      let showSpaceVoice = longPressSpaceRecords || voiceButtonPlacement == .spaceLongPress
      shape
        .fill(Color(uiColor: themeColors.regularKey))
        .overlay(
          shape.strokeBorder(Color(uiColor: themeColors.keyShadow).opacity(0.28), lineWidth: 0.5)
        )
        .overlay(
          HStack(spacing: isActualSize ? 5 : 4) {
            if showSpaceVoice {
              KubaiLineIcon(.mic, size: isActualSize ? 13 : 10.5, strokeWidth: 2.0)
                .foregroundStyle(KeyboardThemeColors.voicePrimaryColor)
            }
            Text(showSpaceVoice ? "OpenLess" : title)
              .font(.system(size: modFontSize, weight: .medium))
              .foregroundStyle(AppDesign.inkSecondary)
              .lineLimit(1)
          }
          .padding(.horizontal, 4)
        )

    case .voiceMic:
      shape
        .fill(KeyboardThemeColors.voiceCapsuleGradient)
        .overlay(
          KubaiLineIcon(.mic, size: isActualSize ? 18 : 13.5, strokeWidth: 2.1)
            .foregroundStyle(.white)
        )

    case .returnKey(let title):
      shape
        .fill(KeyboardThemeColors.voicePrimaryColor)
        .overlay(
          Text(title.isEmpty ? "换行" : title)
            .font(.system(size: modFontSize, weight: .semibold))
            .foregroundStyle(.white)
            .lineLimit(1)
            .minimumScaleFactor(0.75)
            .padding(.horizontal, 2)
        )

    case .spacer:
      Color.clear
    }
  }

  private func modifierKeyCap<Label: View>(
    shape: RoundedRectangle,
    @ViewBuilder label: () -> Label
  ) -> some View {
    shape
      .fill(Color(uiColor: themeColors.specialKey))
      .overlay(
        shape.strokeBorder(Color(uiColor: themeColors.keyShadow).opacity(0.28), lineWidth: 0.5)
      )
      .overlay(
        label()
          .foregroundStyle(Color(uiColor: themeColors.text))
      )
  }
}

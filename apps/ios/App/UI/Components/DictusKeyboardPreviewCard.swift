import OpenLessShared
import SwiftUI
import UIKit

// MARK: - 1:1 OpenLess (Dictus) Keyboard Live Preview Card

/// Mirrors the real `OpenLessKeyboard` extension using `OpenLessKeyboardLayouts`,
/// `KeyPlaneGeometry`, `DictusTheme`, `DictusGlassGroup`, `.dictusGlassCapsule()`,
/// and `DictusVoiceCapsuleButton` as the single source of truth.
struct DictusKeyboardPreviewCard: View {
  let heightScale: KeyboardHeightScale
  let voiceButtonPlacement: VoiceButtonPlacement
  let longPressSpaceRecords: Bool
  var language: KeyboardLanguage = .chinese
  var activeStyleTitle: String = "轻度润色"
  var localizer: InterfaceLocalizer = InterfaceLocalizer()
  var fullSizeGeometry: KeyPlaneGeometry?
  var activeStyleID: String? = nil
  var needsGlobe: Bool? = nil
  var compactHeight: Bool = false
  var regularPad: Bool = false
  var autoCapitalization: Bool = true

  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var isActualSize: Bool {
    fullSizeGeometry != nil
  }

  private var effectiveCompactHeight: Bool {
    isActualSize && compactHeight
  }

  private var effectiveRegularPad: Bool {
    isActualSize && regularPad
  }

  private var resolvedNeedsGlobe: Bool {
    needsGlobe ?? !isActualSize
  }

  private var initialPage: KeyboardPage {
    (language == .english && autoCapitalization) ? .shifted : .normal
  }

  private var theme: DictusTheme {
    let traits = UITraitCollection(traitsFrom: [
      UITraitCollection(userInterfaceStyle: colorScheme == .dark ? .dark : .light),
      UITraitCollection(verticalSizeClass: effectiveCompactHeight ? .compact : .regular),
      UITraitCollection(horizontalSizeClass: effectiveRegularPad ? .regular : .compact),
    ])
    return DictusTheme.current(for: traits)
  }

  private var geometry: KeyPlaneGeometry {
    fullSizeGeometry ?? KeyPlaneGeometry(width: 393)
  }

  private var layout: KeyboardLayoutDefinition {
    OpenLessKeyboardLayouts.build(
      language: language,
      needsGlobe: resolvedNeedsGlobe,
      voiceButtonPlacement: voiceButtonPlacement,
      localizer: localizer
    )
  }

  private var cardScale: CGFloat {
    isActualSize ? 1 : 0.76
  }

  private var previewKeyPlaneHeight: CGFloat {
    if isActualSize {
      return geometry.scaledKeyPlaneHeight(scale: heightScale)
    }
    return (geometry.scaledKeyPlaneHeight(scale: heightScale) * cardScale).rounded()
  }

  private var keyVisualScale: CGFloat {
    if isActualSize {
      return 1
    }
    return min(cardScale, previewKeyPlaneHeight / max(1, geometry.baseKeyPlaneHeight))
  }

  private var keyCornerRadius: CGFloat {
    theme.keyCornerRadius * cardScale
  }

  private var toolbarHeight: CGFloat {
    isActualSize ? KeyPlaneGeometry.toolbarHeight : (KeyPlaneGeometry.toolbarHeight * cardScale).rounded()
  }

  private var modePillLabel: String {
    if activeStyleID == "builtin.raw" {
      return localizer.text("原样")
    }
    return activeStyleTitle == "Raw"
      ? localizer.text("原文")
      : activeStyleTitle
  }

  var body: some View {
    let content = VStack(spacing: 0) {
      toolbarStrip
      keyPlaneGrid
    }
    .background(Color(uiColor: theme.colors.surfaceBackground))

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
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion), value: language)
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion), value: autoCapitalization)
    .accessibilityElement(children: .ignore)
    .accessibilityLabel("OpenLess 键盘预览")
  }

  // MARK: - 52pt Dictus Toolbar Strip (Matches `DictusChrome.idleToolbar`)

  private var toolbarStrip: some View {
    let s = cardScale
    let leftPadding = isActualSize ? geometry.leadingInset : 4 * s
    let rightPadding = isActualSize ? geometry.trailingInset : 4 * s
    let seam = isActualSize ? geometry.division : nil

    return DictusGlassGroup(spacing: 8 * s) {
      if let seam {
        let leftPaneWidth = max(0, seam.minX - leftPadding)
        let rightPaneWidth = max(0, geometry.width - seam.maxX - rightPadding)
        HStack(spacing: 0) {
          clipboardButton(scale: s)
            .frame(width: leftPaneWidth, alignment: .leading)
          Color.clear
            .frame(width: seam.width)
          HStack(spacing: 8 * s) {
            modeMenuCapsule(scale: s, flexibleWidth: true)
            if voiceButtonPlacement == .toolbar {
              previewVoiceCapsule(scale: s)
            }
          }
          .frame(width: rightPaneWidth, alignment: .trailing)
        }
      } else {
        HStack(spacing: 8 * s) {
          clipboardButton(scale: s)
          Spacer(minLength: 4 * s)
          modeMenuCapsule(scale: s, flexibleWidth: false)
          if voiceButtonPlacement == .toolbar {
            previewVoiceCapsule(scale: s)
          }
        }
      }
    }
    .padding(.leading, leftPadding)
    .padding(.trailing, rightPadding)
    .frame(height: toolbarHeight)
    .allowsHitTesting(false)
  }

  private func clipboardButton(scale s: CGFloat) -> some View {
    Image(systemName: "doc.on.clipboard")
      .font(.system(size: 15 * s, weight: .medium))
      .foregroundStyle(.primary)
      .frame(width: DictusCapsuleMetrics.height * s, height: DictusCapsuleMetrics.height * s)
      .dictusGlassCapsule(interactive: false)
  }

  private func modeMenuCapsule(scale s: CGFloat, flexibleWidth: Bool) -> some View {
    HStack(spacing: 5 * s) {
      Image(systemName: "sparkles")
        .font(.system(size: 12 * s, weight: .semibold))
        .foregroundStyle(.secondary)
        .frame(width: 14 * s, alignment: .center)
      Text(verbatim: modePillLabel)
        .font(.system(size: 13 * s, weight: .medium))
        .foregroundStyle(.primary)
        .lineLimit(1)
        .truncationMode(.tail)
        .frame(minWidth: flexibleWidth ? 0 : 60 * s, maxWidth: 60 * s, alignment: .center)
      Image(systemName: "chevron.up.chevron.down")
        .font(.system(size: 9 * s, weight: .semibold))
        .foregroundStyle(.secondary)
        .frame(width: 10 * s, alignment: .center)
    }
    .padding(.horizontal, 10 * s)
    .frame(
      minWidth: flexibleWidth ? 0 : 114 * s,
      maxWidth: 114 * s,
      minHeight: DictusCapsuleMetrics.height * s,
      maxHeight: DictusCapsuleMetrics.height * s
    )
    .dictusGlassCapsule(interactive: false)
  }

  private func previewVoiceCapsule(scale s: CGFloat) -> some View {
    DictusVoiceCapsuleButton(phase: .idle, isEnabled: true, onTap: {})
      .allowsHitTesting(false)
      .scaleEffect(s)
      .frame(width: DictusCapsuleMetrics.width * s, height: DictusCapsuleMetrics.height * s)
  }

  // MARK: - 4-Row Key Plane Driven Directly by `KeyPlaneGeometry`

  private var keyPlaneGrid: some View {
    let plane = geometry
    let page = initialPage
    let rows = layout.rows(for: page, divided: plane.division != nil)
    return GeometryReader { proxy in
      let localPlane = fullSizeGeometry ?? KeyPlaneGeometry(width: proxy.size.width)
      let slots = localPlane.slots(for: rows, height: proxy.size.height)
      ZStack(alignment: .topLeading) {
        ForEach(slots.indices, id: \.self) { row in
          ForEach(slots[row].indices, id: \.self) { index in
            let key = rows[row][index]
            if key.type != .spacer {
              let cap = slots[row][index].cap
              keyCapView(for: key, page: page)
                .frame(width: cap.width, height: cap.height)
                .position(x: cap.midX, y: cap.midY)
            }
          }
        }
      }
    }
    .frame(height: previewKeyPlaneHeight)
  }

  @ViewBuilder
  private func keyCapView(for keyDef: KeyDefinition, page: KeyboardPage) -> some View {
    let shape = RoundedRectangle(cornerRadius: keyCornerRadius, style: .continuous)
    let scale = keyVisualScale
    let symbolSize = (effectiveCompactHeight ? CGFloat(19) : CGFloat(20)) * scale
    let modFontSize = theme.modifierKeyFontSize * scale
    let voiceIconSize = (effectiveCompactHeight ? CGFloat(16) : CGFloat(18)) * scale

    switch keyDef.type {
    case .input(let char, _):
      let isDigit = char.count == 1 && "1234567890".contains(char)
      let useCapital = page != .normal || isDigit
      let charPointSize = (useCapital ? theme.capitalKeyFont.pointSize : theme.lowerKeyFont.pointSize) * scale
      let charWeight: Font.Weight = (!useCapital && !DictusOSVersion.isIOS26OrNewer) ? .light : .regular
      let yOffset: CGFloat = (page == .normal && !isDigit) ? -2.0 * scale : 0

      keyCap(shape: shape, fill: Color(uiColor: theme.colors.regularKey)) {
        Text(verbatim: char)
          .font(.system(size: charPointSize, weight: charWeight))
          .foregroundStyle(Color(uiColor: theme.colors.text))
          .lineLimit(1)
          .minimumScaleFactor(0.5)
          .offset(y: yOffset)
      }

    case .shift:
      let isShiftActive = page == .shifted || page == .capslock
      let symbolName: String = switch page {
      case .capslock: "capslock.fill"
      case .shifted: "shift.fill"
      default: "shift"
      }
      let fill = Color(uiColor: isShiftActive ? theme.colors.shiftActive : theme.colors.specialKey)
      let tint = Color(uiColor: isShiftActive ? theme.colors.shiftTint : theme.colors.text)
      keyCap(shape: shape, fill: fill) {
        Image(systemName: symbolName)
          .font(.system(size: symbolSize, weight: .regular))
          .foregroundStyle(tint)
      }

    case .backspace:
      keyCap(shape: shape, fill: Color(uiColor: theme.colors.specialKey)) {
        Image(systemName: "delete.backward")
          .font(.system(size: symbolSize, weight: .regular))
          .foregroundStyle(Color(uiColor: theme.colors.text))
      }

    case .globe:
      keyCap(shape: shape, fill: Color(uiColor: theme.colors.specialKey)) {
        Image(systemName: "globe")
          .font(.system(size: symbolSize, weight: .regular))
          .foregroundStyle(Color(uiColor: theme.colors.text))
      }

    case .symbols:
      let label = (page == .symbols1 || page == .symbols2)
        ? "ABC"
        : (effectiveRegularPad ? ".?123" : "123")
      keyCap(shape: shape, fill: Color(uiColor: theme.colors.specialKey)) {
        Text(verbatim: label)
          .font(.system(size: modFontSize, weight: .regular))
          .foregroundStyle(Color(uiColor: theme.colors.text))
          .lineLimit(1)
          .minimumScaleFactor(0.5)
          .padding(.horizontal, 2 * scale)
      }

    case .shiftSymbols:
      keyCap(shape: shape, fill: Color(uiColor: theme.colors.specialKey)) {
        if page == .symbols1 {
          Text(verbatim: "#+=")
            .font(.system(size: modFontSize, weight: .regular))
            .foregroundStyle(Color(uiColor: theme.colors.text))
            .lineLimit(1)
            .minimumScaleFactor(0.5)
            .padding(.horizontal, 2 * scale)
        } else if page == .symbols2 {
          Text(verbatim: "123")
            .font(.system(size: modFontSize, weight: .regular))
            .foregroundStyle(Color(uiColor: theme.colors.text))
            .lineLimit(1)
            .minimumScaleFactor(0.5)
            .padding(.horizontal, 2 * scale)
        } else {
          Image(systemName: "shift")
            .font(.system(size: symbolSize, weight: .regular))
            .foregroundStyle(Color(uiColor: theme.colors.text))
        }
      }

    case .languageSwitch(let label):
      keyCap(shape: shape, fill: Color(uiColor: theme.colors.specialKey)) {
        Text(verbatim: label)
          .font(.system(size: modFontSize, weight: .regular))
          .foregroundStyle(Color(uiColor: theme.colors.text))
          .lineLimit(1)
          .minimumScaleFactor(0.5)
          .padding(.horizontal, 2 * scale)
      }

    case .spacebar(let title):
      keyCap(shape: shape, fill: Color(uiColor: theme.colors.regularKey)) {
        Text(verbatim: title)
          .font(.system(size: modFontSize, weight: .regular))
          .foregroundStyle(Color(uiColor: theme.colors.text))
          .lineLimit(1)
          .minimumScaleFactor(0.5)
          .padding(.horizontal, 10 * scale)
      }

    case .voiceMic:
      keyCap(shape: shape, fill: Color(uiColor: KeyboardThemeColors.voicePrimaryUIColor)) {
        Image(systemName: "mic.fill")
          .font(.system(size: voiceIconSize, weight: .semibold))
          .foregroundStyle(.white)
      }

    case .returnKey(let title):
      keyCap(shape: shape, fill: Color(uiColor: theme.colors.specialKey)) {
        if !DictusOSVersion.isIOS26OrNewer, effectiveRegularPad {
          Text(verbatim: title.isEmpty ? localizer.text("换行") : title)
            .font(.system(size: modFontSize, weight: .regular))
            .foregroundStyle(Color(uiColor: theme.colors.text))
            .lineLimit(1)
            .minimumScaleFactor(0.5)
            .padding(.horizontal, 2 * scale)
        } else {
          Image(systemName: "return")
            .font(.system(size: symbolSize, weight: .regular))
            .foregroundStyle(Color(uiColor: theme.colors.text))
        }
      }

    case .spacer:
      Color.clear
    }
  }

  private func keyCap<Label: View>(
    shape: RoundedRectangle,
    fill: Color,
    @ViewBuilder label: () -> Label
  ) -> some View {
    let hasShadow = theme.colors.keyShadow != .clear
    let shadowY: CGFloat = isActualSize ? 1 : keyVisualScale
    return shape
      .fill(fill)
      .shadow(
        color: hasShadow ? Color(uiColor: theme.colors.keyShadow) : .clear,
        radius: 0,
        x: 0,
        y: hasShadow ? shadowY : 0
      )
      .overlay {
        label()
      }
  }
}

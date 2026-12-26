import SwiftUI

// MARK: - Apple Liquid Glass Modifiers (iOS 26+ Native, iOS 16–25 Fallback & Accessibility Legibility)

/// Applies Apple's native Liquid Glass material on iOS 26+ for navigation and control chrome,
/// degrades cleanly to `.regularMaterial` with specular hairline on iOS 16–25, and honors
/// `accessibilityReduceTransparency` & `colorSchemeContrast == .increased` for WCAG AA legibility.
/// Strictly used ONLY on L4/L6/L7 navigation & control chrome, NEVER on L3 content cards.
struct LiquidGlassSurfaceModifier<S: InsettableShape>: ViewModifier {
  let shape: S
  let interactive: Bool
  let tint: Color?
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
  @Environment(\.colorSchemeContrast) private var contrast

  private var highContrastStroke: Color {
    if contrast == .increased {
      return colorScheme == .dark ? Color.white.opacity(0.45) : Color.black.opacity(0.32)
    }
    return AppDesign.separator
  }

  func body(content: Content) -> some View {
    if reduceTransparency {
      content
        .background {
          ZStack {
            shape.fill(AppDesign.surface)
            if let tint {
              shape.fill(tint.opacity(colorScheme == .dark ? 0.28 : 0.16))
            }
          }
        }
        .overlay {
          shape.strokeBorder(highContrastStroke, lineWidth: 1.0)
        }
        .shadow(
          color: colorScheme == .dark ? .clear : Color.black.opacity(0.08),
          radius: colorScheme == .dark ? 0 : 10,
          x: 0,
          y: colorScheme == .dark ? 0 : 3
        )
    } else if #available(iOS 26.0, *) {
      Group {
        if let tint {
          let softTint = tint.opacity(colorScheme == .dark ? 0.26 : 0.14)
          if interactive {
            content.glassEffect(.regular.tint(softTint).interactive(), in: shape)
          } else {
            content.glassEffect(.regular.tint(softTint), in: shape)
          }
        } else {
          if interactive {
            content.glassEffect(.regular.interactive(), in: shape)
          } else {
            content.glassEffect(.regular, in: shape)
          }
        }
      }
      .overlay {
        if contrast == .increased {
          shape.strokeBorder(highContrastStroke, lineWidth: 1.0)
            .allowsHitTesting(false)
        }
      }
    } else {
      content
        .background {
          ZStack {
            shape.fill(.regularMaterial)
            if let tint {
              shape.fill(tint.opacity(colorScheme == .dark ? 0.24 : 0.14))
            } else {
              shape.fill(
                colorScheme == .dark
                  ? Color(white: 0.14).opacity(0.65)
                  : Color.white.opacity(0.55)
              )
            }
          }
        }
        .overlay {
          if contrast == .increased {
            shape.strokeBorder(highContrastStroke, lineWidth: 1.0)
          } else {
            shape.strokeBorder(
              LinearGradient(
                colors: colorScheme == .dark
                  ? [Color.white.opacity(0.22), Color.white.opacity(0.08)]
                  : [Color.white.opacity(0.88), Color.white.opacity(0.45)],
                startPoint: .top,
                endPoint: .bottom
              ),
              lineWidth: 0.65
            )
          }
        }
        .shadow(
          color: colorScheme == .dark ? .clear : Color.black.opacity(0.08),
          radius: colorScheme == .dark ? 0 : 12,
          x: 0,
          y: colorScheme == .dark ? 0 : 4
        )
    }
  }
}

/// Applies Apple's native Liquid Glass floating panel material on iOS 26+ (for `+` flyout menus,
/// popovers, centered lift menus, and lightweight editor sheets), with `.ultraThinMaterial` +
/// specular hairline fallback on iOS 16–25 and high-contrast opaque fallback under Reduce Transparency.
struct LiquidGlassFloatingPanelModifier: ViewModifier {
  let cornerRadius: CGFloat
  let interactive: Bool
  let tint: Color?
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
  @Environment(\.colorSchemeContrast) private var contrast

  private var highContrastStroke: Color {
    if contrast == .increased {
      return colorScheme == .dark ? Color.white.opacity(0.48) : Color.black.opacity(0.36)
    }
    return AppDesign.separator
  }

  func body(content: Content) -> some View {
    let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
    if reduceTransparency {
      content
        .background {
          ZStack {
            shape.fill(AppDesign.surface)
            if let tint {
              shape.fill(tint.opacity(colorScheme == .dark ? 0.24 : 0.14))
            }
          }
        }
        .overlay {
          shape.strokeBorder(highContrastStroke, lineWidth: 1.0)
        }
        .shadow(
          color: Color.black.opacity(colorScheme == .dark ? 0.45 : 0.14),
          radius: 18,
          x: 0,
          y: 8
        )
    } else if #available(iOS 26.0, *) {
      Group {
        if let tint {
          let softTint = tint.opacity(colorScheme == .dark ? 0.26 : 0.14)
          if interactive {
            content.glassEffect(.regular.tint(softTint).interactive(), in: shape)
          } else {
            content.glassEffect(.regular.tint(softTint), in: shape)
          }
        } else {
          if interactive {
            content.glassEffect(.regular.interactive(), in: shape)
          } else {
            content.glassEffect(.regular, in: shape)
          }
        }
      }
      .overlay {
        if contrast == .increased {
          shape.strokeBorder(highContrastStroke, lineWidth: 1.0)
            .allowsHitTesting(false)
        }
      }
    } else {
      content
        .background {
          ZStack {
            shape.fill(.ultraThinMaterial)
            if let tint {
              shape.fill(tint.opacity(colorScheme == .dark ? 0.24 : 0.14))
            } else {
              shape.fill(
                colorScheme == .dark
                  ? Color(white: 0.14).opacity(0.62)
                  : Color.white.opacity(0.48)
              )
            }
          }
        }
        .overlay {
          if contrast == .increased {
            shape.strokeBorder(highContrastStroke, lineWidth: 1.0)
          } else {
            shape.strokeBorder(
              LinearGradient(
                colors: colorScheme == .dark
                  ? [Color.white.opacity(0.24), Color.white.opacity(0.07)]
                  : [Color.white.opacity(0.92), Color.white.opacity(0.42)],
                startPoint: .topLeading,
                endPoint: .bottomTrailing
              ),
              lineWidth: 0.75
            )
          }
        }
        .shadow(
          color: colorScheme == .dark ? Color.black.opacity(0.38) : Color.black.opacity(0.12),
          radius: colorScheme == .dark ? 20 : 24,
          x: 0,
          y: 8
        )
    }
  }
}

/// Applies prominent tinted Apple Liquid Glass for primary/destructive CTA buttons & capsules.
/// Maintains WCAG AA legibility for white foregrounds over both bright white cards and dark canvases.
struct LiquidGlassProminentModifier<S: InsettableShape>: ViewModifier {
  let tint: Color
  let shape: S
  let interactive: Bool
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
  @Environment(\.colorSchemeContrast) private var contrast

  func body(content: Content) -> some View {
    if reduceTransparency {
      content
        .foregroundStyle(.white)
        .background { shape.fill(tint) }
        .overlay {
          shape.strokeBorder(
            Color.white.opacity(contrast == .increased ? 0.55 : 0.22),
            lineWidth: contrast == .increased ? 1.0 : 0.75
          )
        }
    } else if #available(iOS 26.0, *) {
      let styledContent = content.foregroundStyle(.white)
      Group {
        if interactive {
          styledContent.glassEffect(.regular.tint(tint).interactive(), in: shape)
        } else {
          styledContent.glassEffect(.regular.tint(tint), in: shape)
        }
      }
      .overlay {
        if contrast == .increased {
          shape.strokeBorder(Color.white.opacity(0.55), lineWidth: 1.0)
            .allowsHitTesting(false)
        }
      }
    } else {
      content
        .foregroundStyle(.white)
        .background {
          ZStack {
            shape.fill(.regularMaterial)
            shape.fill(tint.opacity(0.86))
          }
        }
        .overlay {
          shape.strokeBorder(
            LinearGradient(
              colors: [
                Color.white.opacity(colorScheme == .dark ? 0.32 : 0.58),
                Color.white.opacity(0.08),
              ],
              startPoint: .top,
              endPoint: .bottom
            ),
            lineWidth: contrast == .increased ? 1.0 : 0.75
          )
        }
        .shadow(
          color: tint.opacity(colorScheme == .dark ? 0.24 : 0.28),
          radius: 10,
          x: 0,
          y: 4
        )
    }
  }
}

/// Sliding highlight capsule inside Liquid Glass floating menus (`+` flyout & centered lift menu).
/// Uses `.clear.interactive()` on iOS 26+ so active/hovered items glide over the parent glass
/// surface without double-blurring, and stays high-contrast under Reduce Transparency.
struct LiquidGlassSelectionHighlightModifier: ViewModifier {
  let tint: Color?
  let cornerRadius: CGFloat
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

  func body(content: Content) -> some View {
    let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
    let fillColor: Color = {
      if let tint {
        return tint.opacity(colorScheme == .dark ? 0.26 : 0.14)
      }
      return colorScheme == .dark ? Color.white.opacity(0.16) : Color.black.opacity(0.075)
    }()

    if reduceTransparency {
      content
        .background(shape.fill(fillColor))
        .overlay(shape.strokeBorder(AppDesign.separator, lineWidth: 0.75))
    } else if #available(iOS 26.0, *) {
      if let tint {
        content
          .background(shape.fill(fillColor))
          .glassEffect(.clear.tint(tint.opacity(0.18)).interactive(), in: shape)
      } else {
        content
          .background(shape.fill(fillColor))
          .glassEffect(.clear.interactive(), in: shape)
      }
    } else {
      content
        .background(shape.fill(fillColor))
        .overlay {
          shape.strokeBorder(
            Color.white.opacity(colorScheme == .dark ? 0.18 : 0.65),
            lineWidth: 0.6
          )
        }
    }
  }
}

/// Tactile Liquid Glass button style with spring scale feedback (`0.965`) and a translucent
/// press sheen overlay conforming to the button's shape.
struct LiquidGlassPressButtonStyle: ButtonStyle {
  var pressedScale: CGFloat = 0.965
  var highlightCornerRadius: CGFloat? = nil
  var showPressOverlay: Bool = true
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .overlay {
        if showPressOverlay && configuration.isPressed {
          Group {
            if let radius = highlightCornerRadius {
              RoundedRectangle(cornerRadius: radius, style: .continuous)
                .fill(colorScheme == .dark ? Color.white.opacity(0.12) : Color.black.opacity(0.06))
            } else {
              Capsule()
                .fill(Color.white.opacity(colorScheme == .dark ? 0.14 : 0.24))
            }
          }
          .allowsHitTesting(false)
        }
      }
      .scaleEffect(configuration.isPressed && !reduceMotion ? pressedScale : 1.0)
      .animation(
        AppDesign.Motion.resolve(.spring(response: 0.22, dampingFraction: 0.74), reduceMotion: reduceMotion),
        value: configuration.isPressed
      )
  }
}

/// Handles hardware keyboard Escape on iOS 17+ to close floating Liquid Glass menus & search.
private struct EscapeKeyDismissModifier: ViewModifier {
  let isEnabled: Bool
  let action: () -> Void

  func body(content: Content) -> some View {
    if #available(iOS 17.0, *), isEnabled {
      content.onKeyPress(.escape) {
        action()
        return .handled
      }
    } else {
      content
    }
  }
}

extension View {
  func liquidGlass<S: InsettableShape>(
    in shape: S,
    interactive: Bool = true,
    tint: Color? = nil
  ) -> some View {
    modifier(LiquidGlassSurfaceModifier(shape: shape, interactive: interactive, tint: tint))
  }

  func liquidGlassCapsule(interactive: Bool = true, tint: Color? = nil) -> some View {
    modifier(LiquidGlassSurfaceModifier(shape: Capsule(), interactive: interactive, tint: tint))
  }

  func liquidGlassCircle(interactive: Bool = true, tint: Color? = nil) -> some View {
    modifier(LiquidGlassSurfaceModifier(shape: Circle(), interactive: interactive, tint: tint))
  }

  func liquidGlassFloatingPanel(
    cornerRadius: CGFloat = 28,
    interactive: Bool = true,
    tint: Color? = nil
  ) -> some View {
    modifier(
      LiquidGlassFloatingPanelModifier(
        cornerRadius: cornerRadius,
        interactive: interactive,
        tint: tint
      )
    )
  }

  func liquidGlassProminent<S: InsettableShape>(
    tint: Color,
    shape: S,
    interactive: Bool = true
  ) -> some View {
    modifier(LiquidGlassProminentModifier(tint: tint, shape: shape, interactive: interactive))
  }

  func liquidGlassProminent(
    tint: Color,
    interactive: Bool = true
  ) -> some View {
    modifier(LiquidGlassProminentModifier(tint: tint, shape: Capsule(), interactive: interactive))
  }

  func liquidGlassSelectionPill(tint: Color? = nil, cornerRadius: CGFloat = 18) -> some View {
    modifier(LiquidGlassSelectionHighlightModifier(tint: tint, cornerRadius: cornerRadius))
  }

  /// Applies a clean sheet corner radius on iOS 16.4+. When `opaqueContent` is true
  /// (the default for full-bleed `.opaqueRouteSurface()` sheets), skips redundant
  /// `.presentationBackground(.ultraThinMaterial)` so GPU doesn't blur an occluded backdrop.
  @ViewBuilder
  func liquidGlassSheetPresentation(
    cornerRadius: CGFloat = AppDesign.Radius.sheet,
    opaqueContent: Bool = true
  ) -> some View {
    if #available(iOS 16.4, *) {
      if opaqueContent {
        self
          .presentationCornerRadius(cornerRadius)
      } else {
        self
          .presentationBackground(.ultraThinMaterial)
          .presentationCornerRadius(cornerRadius)
      }
    } else {
      self
    }
  }

  /// Associates a view with a Liquid Glass morphing identity on iOS 26+.
  @ViewBuilder
  func liquidGlassID<ID: Hashable & Sendable>(_ id: ID, in namespace: Namespace.ID) -> some View {
    if #available(iOS 26.0, *) {
      self.glassEffectID(id, in: namespace)
    } else {
      self
    }
  }

  func onEscapeKey(isEnabled: Bool = true, action: @escaping () -> Void) -> some View {
    modifier(EscapeKeyDismissModifier(isEnabled: isEnabled, action: action))
  }
}

/// Wraps sibling Liquid Glass controls in Apple's `GlassEffectContainer` on iOS 26+
/// so proximate glass shapes fluidly blend and morph into one another.
struct LiquidGlassGroup<Content: View>: View {
  let spacing: CGFloat
  @ViewBuilder let content: () -> Content

  init(spacing: CGFloat = 14, @ViewBuilder content: @escaping () -> Content) {
    self.spacing = spacing
    self.content = content
  }

  var body: some View {
    if #available(iOS 26.0, *) {
      GlassEffectContainer(spacing: spacing) {
        content()
      }
    } else {
      content()
    }
  }
}

// MARK: - Standardized 44×44 Circular Liquid Glass Toolbar Button

struct LiquidGlassCircleButton: View {
  private let kubaiIcon: KubaiLineName
  let accessibilityLabel: String
  var foreground: Color = AppDesign.ink
  var tint: Color? = nil
  var size: CGFloat = 44
  var iconSize: CGFloat = 19
  let action: () -> Void

  @State private var iconPulse = 0

  init(
    icon: KubaiLineName,
    accessibilityLabel: String,
    foreground: Color = AppDesign.ink,
    tint: Color? = nil,
    size: CGFloat = 44,
    iconSize: CGFloat = 19,
    action: @escaping () -> Void
  ) {
    self.kubaiIcon = icon
    self.accessibilityLabel = accessibilityLabel
    self.foreground = foreground
    self.tint = tint
    self.size = size
    self.iconSize = iconSize
    self.action = action
  }

  init(
    systemName: String,
    accessibilityLabel: String,
    foreground: Color = AppDesign.ink,
    tint: Color? = nil,
    size: CGFloat = 44,
    action: @escaping () -> Void
  ) {
    self.kubaiIcon = KubaiLineName.fromLegacySymbol(systemName)
    self.accessibilityLabel = accessibilityLabel
    self.foreground = foreground
    self.tint = tint
    self.size = size
    self.iconSize = 19
    self.action = action
  }

  var body: some View {
    Button {
      iconPulse += 1
      AppHaptics.selection()
      action()
    } label: {
      Group {
        if let tint {
          KubaiLineIcon(kubaiIcon, size: iconSize, strokeWidth: 2.1, pulseTrigger: iconPulse)
            .foregroundStyle(.white)
            .frame(width: size, height: size)
            .contentShape(Circle())
            .liquidGlassProminent(tint: tint, shape: Circle(), interactive: true)
        } else {
          KubaiLineIcon(kubaiIcon, size: iconSize, strokeWidth: 2.1, pulseTrigger: iconPulse)
            .foregroundStyle(foreground)
            .frame(width: size, height: size)
            .contentShape(Circle())
            .liquidGlassCircle(interactive: true)
        }
      }
    }
    .buttonStyle(LiquidGlassPressButtonStyle())
    .accessibilityLabel(accessibilityLabel)
  }
}

// MARK: - Bottom 48pt Floating Liquid Glass Search Bar (L2 Task Pages)

/// Floating 48pt Liquid Glass search bar pinned at the bottom of L2 search-task pages
/// (History, Style Market, Translation). Adapts vertically under Accessibility Dynamic Type.
struct FloatingLiquidSearchBar: View {
  @Binding var text: String
  let placeholder: String
  var onSubmit: (() -> Void)? = nil
  @FocusState private var focused: Bool
  @Namespace private var searchGlassNS
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var isExpanded: Bool {
    focused || !text.isEmpty
  }

  private var morphAnimation: Animation {
    AppDesign.Motion.resolve(
      AppDesign.Motion.continuity(duration: isExpanded ? 0.38 : 0.34),
      reduceMotion: reduceMotion
    )
  }

  var body: some View {
    LiquidGlassGroup(spacing: 10) {
      HStack(spacing: 10) {
        HStack(spacing: 8) {
          KubaiLineIcon(.search, size: 18, strokeWidth: 1.9)
            .foregroundStyle(AppDesign.inkSecondary)

          TextField(placeholder, text: $text)
            .textFieldStyle(.plain)
            .font(.callout)
            .foregroundStyle(AppDesign.ink)
            .submitLabel(.search)
            .focused($focused)
            .onSubmit { onSubmit?() }
        }
        .padding(.leading, 16)
        .padding(.trailing, 38)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, minHeight: 48)
        .overlay(alignment: .trailing) {
          let showClear = !text.isEmpty && !focused
          Button {
            AppHaptics.selection()
            withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion)) {
              text = ""
            }
          } label: {
            KubaiLineIcon(.xmark, size: 12, strokeWidth: 2.3)
              .foregroundStyle(AppDesign.inkSecondary)
              .frame(width: 24, height: 24)
              .liquidGlassCircle(interactive: true)
              .frame(width: 40, height: 40)
              .contentShape(Rectangle())
          }
          .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
          .padding(.trailing, 4)
          .opacity(showClear ? 1 : 0)
          .scaleEffect(showClear || reduceMotion ? 1 : 0.85)
          .allowsHitTesting(showClear)
          .accessibilityHidden(!showClear)
          .animation(AppDesign.Motion.resolve(.easeOut(duration: 0.16), reduceMotion: reduceMotion), value: showClear)
          .accessibilityLabel("清空搜索内容")
        }
        .liquidGlassCapsule(interactive: true)
        .liquidGlassID("floatingSearch.pill", in: searchGlassNS)

        if isExpanded {
          Button {
            AppHaptics.selection()
            closeSearch()
          } label: {
            KubaiLineIcon(.xmark, size: 18, strokeWidth: 2.2)
              .foregroundStyle(AppDesign.ink)
              .frame(width: 48, height: 48)
              .contentShape(Circle())
              .liquidGlassCircle(interactive: true)
          }
          .buttonStyle(LiquidGlassPressButtonStyle())
          .liquidGlassID("floatingSearch.close", in: searchGlassNS)
          .transition(
            reduceMotion
              ? .opacity
              : .asymmetric(
                insertion: .offset(x: 16).combined(with: .scale(scale: 0.92)).combined(with: .opacity),
                removal: .offset(x: 10).combined(with: .opacity)
              )
          )
          .accessibilityLabel("关闭搜索")
        }
      }
    }
    .frame(minHeight: 48)
    .padding(.horizontal, AppDesign.Space.page)
    .padding(.bottom, 10)
    .animation(morphAnimation, value: isExpanded)
    .onEscapeKey(isEnabled: isExpanded) {
      closeSearch()
    }
  }

  private func closeSearch() {
    let exitAnim = AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.34), reduceMotion: reduceMotion)
    withAnimation(exitAnim) {
      text = ""
      focused = false
    }
  }
}

// MARK: - Sliding Segmented Control (Flat / Glass Pill)

struct SlidingSegmentPicker<Option: Hashable & Identifiable>: View {
  let options: [Option]
  @Binding var selection: Option
  let title: (Option) -> String
  @Namespace private var pillNS
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    LiquidGlassGroup(spacing: 4) {
      HStack(spacing: 4) {
        ForEach(options) { option in
          let selected = option == selection
          Button {
            AppHaptics.selection()
            withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
              selection = option
            }
          } label: {
            StableWeightLabel(
              title(option),
              font: .subheadline.weight(.medium),
              activeFont: .subheadline.weight(.semibold),
              isActive: selected
            )
            .foregroundStyle(selected ? AppDesign.ink : AppDesign.inkSecondary)
            .frame(maxWidth: .infinity)
            .frame(minHeight: 36)
            .background {
              if selected {
                Capsule()
                  .fill(
                    colorScheme == .dark
                      ? Color.white.opacity(0.14)
                      : Color.white.opacity(0.68)
                  )
                  .liquidGlassCapsule(interactive: true)
                  .matchedGeometryIfMotion(id: "segment-pill", in: pillNS, reduceMotion: reduceMotion)
              }
            }
            .contentShape(Capsule())
          }
          .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.975))
        }
      }
      .padding(4)
      .liquidGlassCapsule(interactive: false)
    }
  }
}

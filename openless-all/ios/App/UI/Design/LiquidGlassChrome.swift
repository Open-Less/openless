import SwiftUI

// MARK: - Apple Liquid Glass Modifiers (iOS 26+ Native, iOS 16–25 Regular Material Fallback)

/// Applies Apple's native Liquid Glass material on iOS 26+ for navigation and control chrome,
/// and degrades cleanly to `.regularMaterial` with a hairline border on iOS 16–25.
/// Strictly used ONLY on L4/L6/L7 navigation & control chrome, NEVER on L3 content cards.
struct LiquidGlassSurfaceModifier<S: InsettableShape>: ViewModifier {
  let shape: S
  let interactive: Bool
  let tint: Color?
  @Environment(\.colorScheme) private var colorScheme

  func body(content: Content) -> some View {
    if #available(iOS 26.0, *) {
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
        .shadow(
          color: colorScheme == .dark ? .clear : Color.black.opacity(0.08),
          radius: colorScheme == .dark ? 0 : 12,
          x: 0,
          y: colorScheme == .dark ? 0 : 4
        )
    }
  }
}

/// Applies Apple's native Liquid Glass floating panel material on iOS 26+ (for popovers,
/// flyout menus, docked overlays, and centered lift sheets), with a high-craft `.ultraThinMaterial`
/// + specular hairline border + ambient shadow fallback on iOS 16–25.
struct LiquidGlassFloatingPanelModifier: ViewModifier {
  let cornerRadius: CGFloat
  let interactive: Bool
  let tint: Color?
  @Environment(\.colorScheme) private var colorScheme

  func body(content: Content) -> some View {
    let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
    if #available(iOS 26.0, *) {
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
                  : Color.white.opacity(0.45)
              )
            }
          }
        }
        .overlay {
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
        .shadow(
          color: colorScheme == .dark ? Color.black.opacity(0.35) : Color.black.opacity(0.11),
          radius: colorScheme == .dark ? 18 : 22,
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

  func body(content: Content) -> some View {
    if #available(iOS 26.0, *) {
      let styledContent = content.foregroundStyle(.white)
      if interactive {
        styledContent.glassEffect(.regular.tint(tint).interactive(), in: shape)
      } else {
        styledContent.glassEffect(.regular.tint(tint), in: shape)
      }
    } else {
      content
        .foregroundStyle(.white)
        .background {
          ZStack {
            shape.fill(.regularMaterial)
            shape.fill(tint.opacity(0.84))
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
            lineWidth: 0.75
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

/// Interactive Liquid Glass capsule row nested inside a floating glass menu panel
/// (e.g. `+` flyout menu options and centered long-press action menus). Uses `.clear.interactive()`
/// on iOS 26+ to preserve tactile glass refraction without double-blurring the parent panel.
struct LiquidGlassMenuRowModifier: ViewModifier {
  let tint: Color?
  @Environment(\.colorScheme) private var colorScheme

  func body(content: Content) -> some View {
    let shape = Capsule()
    let baseContent = content
      .background {
        ZStack {
          shape.fill(
            colorScheme == .dark
              ? Color.white.opacity(0.09)
              : Color.white.opacity(0.46)
          )
          if let tint {
            shape.fill(tint.opacity(colorScheme == .dark ? 0.16 : 0.10))
          }
        }
      }
      .overlay {
        shape.strokeBorder(
          LinearGradient(
            colors: colorScheme == .dark
              ? [Color.white.opacity(0.22), Color.white.opacity(0.06)]
              : [Color.white.opacity(0.92), Color.white.opacity(0.38)],
            startPoint: .top,
            endPoint: .bottom
          ),
          lineWidth: 0.65
        )
      }

    if #available(iOS 26.0, *) {
      if let tint {
        baseContent.glassEffect(.clear.tint(tint.opacity(0.18)).interactive(), in: shape)
      } else {
        baseContent.glassEffect(.clear.interactive(), in: shape)
      }
    } else {
      baseContent
    }
  }
}

/// Borderless interactive menu row for floating Liquid Glass popovers and menus
/// (`+` flyout menu and centered long-press menus). Renders ZERO resting background, border, or
/// nested glass bevel so rows sit cleanly on the parent Liquid Glass panel matching the official design,
/// while press feedback is provided by `LiquidGlassPressButtonStyle`.
struct LiquidGlassInteractiveMenuRowModifier: ViewModifier {
  let tint: Color?
  let cornerRadius: CGFloat

  func body(content: Content) -> some View {
    content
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

  func liquidGlassMenuRow(tint: Color? = nil) -> some View {
    modifier(LiquidGlassMenuRowModifier(tint: tint))
  }

  func liquidGlassInteractiveMenuRow(tint: Color? = nil, cornerRadius: CGFloat = 20) -> some View {
    modifier(LiquidGlassInteractiveMenuRowModifier(tint: tint, cornerRadius: cornerRadius))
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

// MARK: - Horizontal Liquid Metaball Split Bridge (Search Pill <-> Circular `×`)

/// Lightweight Metal GPU horizontal metaball bridge matching `mobile-ui-wireframe.html` (`.lg-search-goo`).
/// Renders ONLY while transitioning (`0.02 < progress < 0.88`) so the circular `×` visibly pulls out from
/// inside the right end of the search pill with physical surface-tension adhesion, snaps cleanly apart at
/// resting gap, and dissolves to 0% overhead at rest so native Apple Liquid Glass stays 100% crisp.
struct LiquidHorizontalSplitMetaballLayer: View, Animatable {
  nonisolated var progress: CGFloat
  let barHeight: CGFloat
  let circleSize: CGFloat
  let gap: CGFloat
  let expandsFromTrailingCircle: Bool
  let fillColor: Color
  let rimColor: Color

  nonisolated var animatableData: CGFloat {
    get { progress }
    set { progress = newValue }
  }

  private let pad: CGFloat = 18

  var body: some View {
    let clamped = min(max(progress, 0), 1)
    let opacity: Double = {
      if clamped <= 0.015 { return 0 }
      if clamped < 0.10 { return Double((clamped - 0.015) / 0.085) }
      if clamped <= 0.62 { return 1.0 }
      if clamped < 0.88 { return Double(1.0 - (clamped - 0.62) / 0.26) }
      return 0
    }()

    Canvas { context, size in
      guard opacity > 0.001 else { return }
      let usableWidth = max(circleSize, size.width - pad * 2)
      let y = (size.height - barHeight) * 0.5
      let circleY = (size.height - circleSize) * 0.5
      let smooth = clamped * clamped * (3.0 - 2.0 * clamped)

      // Right-anchored circular `×` droplet
      let rightEdge = size.width - pad
      let dotRect = CGRect(x: rightEdge - circleSize, y: circleY, width: circleSize, height: circleSize)

      // Search pill droplet:
      // - On Settings top bar (`expandsFromTrailingCircle == true`): starts as the 44×44 `🔍` circle at rightEdge,
      //   stretches leftward to fill width while pulling its right edge leftward by `circleSize + gap` so `×` splits off.
      // - On bottom search bar (`expandsFromTrailingCircle == false`): starts full width (`usableWidth`) and pulls
      //   its right edge leftward by `circleSize + gap` so `×` emerges out of the right end.
      let pillRight = rightEdge - (circleSize + gap) * smooth
      let pillLeft: CGFloat = expandsFromTrailingCircle
        ? (rightEdge - circleSize) - (usableWidth - circleSize) * smooth
        : pad
      let pillWidth = max(circleSize, pillRight - pillLeft)
      let pillRect = CGRect(x: pillLeft, y: y, width: pillWidth, height: barHeight)

      let pillPath = Path(roundedRect: pillRect, cornerRadius: barHeight * 0.5, style: .continuous)
      let dotPath = Path(roundedRect: dotRect, cornerRadius: circleSize * 0.5, style: .continuous)

      var rimCtx = context
      rimCtx.addFilter(.alphaThreshold(min: 0.46, color: rimColor))
      rimCtx.addFilter(.blur(radius: 8.5))
      rimCtx.drawLayer { ctx in
        ctx.fill(pillPath, with: .color(.white))
        ctx.fill(dotPath, with: .color(.white))
      }

      var bodyCtx = context
      bodyCtx.addFilter(.alphaThreshold(min: 0.52, color: fillColor))
      bodyCtx.addFilter(.blur(radius: 8.5))
      bodyCtx.drawLayer { ctx in
        ctx.fill(pillPath, with: .color(.white))
        ctx.fill(dotPath, with: .color(.white))
      }
    }
    .padding(-pad)
    .opacity(opacity)
    .allowsHitTesting(false)
    .accessibilityHidden(true)
  }
}

// MARK: - Bottom 48pt Floating Liquid Glass Search Bar (L2 Task Pages)

/// Floating 48pt Liquid Glass search bar pinned at the bottom of L2 search-task pages
/// (History, Style Market, Translation). Features true horizontal Liquid Glass sticky separation
/// (`GlassEffectContainer` + `.glassEffectID` + Metal metaball bridge) when the right `×` circle splits off.
struct FloatingLiquidSearchBar: View {
  @Binding var text: String
  let placeholder: String
  var onSubmit: (() -> Void)? = nil
  @FocusState private var focused: Bool
  @Namespace private var searchGlassNS
  @Environment(\.colorScheme) private var colorScheme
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
        .frame(maxWidth: .infinity)
        .frame(height: 48)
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
            let exitAnim = AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.34), reduceMotion: reduceMotion)
            withAnimation(exitAnim) {
              text = ""
              focused = false
            }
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
    .frame(height: 48)
    .padding(.horizontal, AppDesign.Space.page)
    .padding(.bottom, 10)
    .animation(morphAnimation, value: isExpanded)
  }
}

// MARK: - Inline Expandable Top Search Bar (Settings Root — Zero DisplayMode Twitch & Zero Stutter)

/// Single-container header bar for Settings root: keeps the large title height stable
/// and expands cleanly into an active search capsule + adjacent `×` without colliding
/// Metal Liquid Glass ID morphs with keyboard presentation.
struct InlineSettingsHeaderBar: View {
  let title: String
  @Binding var searchOpen: Bool
  @Binding var searchQuery: String
  let searchPlaceholder: String

  @FocusState private var focused: Bool
  @State private var searchIconPulse = 0
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      HStack(spacing: 10) {
        if !searchOpen {
          Text(title)
            .font(.largeTitle.weight(.bold))
            .foregroundStyle(AppDesign.ink)
            .lineLimit(1)
            .transition(.opacity)
        }

        Spacer(minLength: 0)

        HStack(spacing: 8) {
          if searchOpen {
            HStack(spacing: 8) {
              KubaiLineIcon(.search, size: 17, strokeWidth: 1.9, pulseTrigger: searchIconPulse)
                .foregroundStyle(AppDesign.inkSecondary)

              TextField(searchPlaceholder, text: $searchQuery)
                .textFieldStyle(.plain)
                .font(.subheadline)
                .foregroundStyle(AppDesign.ink)
                .focused($focused)
                .submitLabel(.search)
                .accessibilityIdentifier("settingsSearchField")

              if !searchQuery.isEmpty {
                Button {
                  AppHaptics.selection()
                  searchQuery = ""
                } label: {
                  KubaiLineIcon(.xmark, size: 11, strokeWidth: 2.4)
                    .foregroundStyle(AppDesign.inkSecondary)
                    .frame(width: 24, height: 24)
                    .liquidGlassCircle(interactive: true)
                    .frame(width: 40, height: 40)
                    .contentShape(Rectangle())
                }
                .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
                .padding(.trailing, -8)
                .accessibilityLabel("清空")
              }
            }
            .padding(.horizontal, 14)
            .frame(maxWidth: .infinity)
            .frame(height: 44)
            .liquidGlassCapsule(interactive: true)
            .transition(.scale(scale: 0.94, anchor: .trailing).combined(with: .opacity))

            Button {
              AppHaptics.selection()
              closeSearch()
            } label: {
              KubaiLineIcon(.xmark, size: 18, strokeWidth: 2.2)
                .foregroundStyle(AppDesign.ink)
                .frame(width: 44, height: 44)
                .contentShape(Circle())
                .liquidGlassCircle(interactive: true)
            }
            .buttonStyle(LiquidGlassPressButtonStyle())
            .transition(.scale(scale: 0.84).combined(with: .opacity))
            .accessibilityLabel("关闭搜索")
            .accessibilityIdentifier("settingsSearchClose")
          } else {
            Button {
              searchIconPulse += 1
              AppHaptics.selection()
              openSearch()
            } label: {
              KubaiLineIcon(.search, size: 19, strokeWidth: 1.9, pulseTrigger: searchIconPulse)
                .foregroundStyle(AppDesign.ink)
                .frame(width: 44, height: 44)
                .contentShape(Circle())
                .liquidGlassCircle(interactive: true)
            }
            .buttonStyle(LiquidGlassPressButtonStyle())
            .transition(.scale(scale: 0.86).combined(with: .opacity))
            .accessibilityLabel("搜索设置")
            .accessibilityIdentifier("settingsSearchButton")
          }
        }
      }
      .frame(minHeight: 44)
    }
    .padding(.top, 4)
  }

  private func openSearch() {
    withAnimation(AppDesign.Motion.resolve(.easeOut(duration: 0.20), reduceMotion: reduceMotion)) {
      searchOpen = true
    }
    Task { @MainActor in
      focused = true
    }
  }

  private func closeSearch() {
    focused = false
    withAnimation(AppDesign.Motion.resolve(.easeOut(duration: 0.18), reduceMotion: reduceMotion)) {
      searchQuery = ""
      searchOpen = false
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
              .frame(height: 36)
              .background {
                if selected {
                  Capsule()
                    .fill(
                      colorScheme == .dark
                        ? Color.white.opacity(0.14)
                        : Color.white.opacity(0.68)
                    )
                    .liquidGlassCapsule(interactive: true)
                    .matchedGeometryEffect(id: "segment-pill", in: pillNS)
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

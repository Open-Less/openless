import SwiftUI

// MARK: - Apple Liquid Glass Modifiers (iOS 26+ Native, iOS 16–25 Material Fallback)

/// Applies Apple's native Liquid Glass material on iOS 26+ for navigation and control surfaces,
/// and degrades cleanly to ultra-thin material with a hairline border on iOS 16–25.
/// Per Apple HIG & L0–L7 architecture, use ONLY on navigation/control chrome (bars, floating pills, FABs, menus, toasts),
/// NEVER on L3 content cards or list backgrounds.
struct LiquidGlassSurfaceModifier<S: InsettableShape>: ViewModifier {
  let shape: S
  let interactive: Bool
  let tint: Color?
  @Environment(\.colorScheme) private var colorScheme

  func body(content: Content) -> some View {
    if #available(iOS 26.0, *) {
      if let tint {
        if interactive {
          content.glassEffect(.regular.tint(tint).interactive(), in: shape)
        } else {
          content.glassEffect(.regular.tint(tint), in: shape)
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
                  ? Color(white: 0.14).opacity(0.65)
                  : Color.white.opacity(0.55)
              )
            }
          }
        }
        .overlay {
          shape.strokeBorder(
            colorScheme == .dark
              ? Color.white.opacity(0.14)
              : Color.white.opacity(0.75),
            lineWidth: 0.6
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
      AppHaptics.selection()
      action()
    } label: {
      KubaiLineIcon(kubaiIcon, size: iconSize, strokeWidth: 2.1)
        .foregroundStyle(foreground)
        .frame(width: size, height: size)
        .contentShape(Circle())
    }
    .buttonStyle(.plain)
    .liquidGlassCircle(interactive: true, tint: tint)
    .accessibilityLabel(accessibilityLabel)
  }
}

// MARK: - Bottom 48pt Floating Liquid Glass Search Bar (L2 Task Pages)

/// Floating 48pt Liquid Glass search bar pinned at the bottom of L2 search-task pages
/// (History, Style Market, Translation). Uses one shared geometry container (`GlassEffectContainer`)
/// with zero twitching or double magnifying-glass artifacts.
struct FloatingLiquidSearchBar: View {
  @Binding var text: String
  let placeholder: String
  var onSubmit: (() -> Void)? = nil
  @FocusState private var focused: Bool
  @Namespace private var glassNS
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var isExpanded: Bool {
    focused || !text.isEmpty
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

          if !text.isEmpty && !focused {
            Button {
              withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
                text = ""
              }
            } label: {
              KubaiLineIcon(.xmark, size: 12, strokeWidth: 2.3)
                .foregroundStyle(AppDesign.inkSecondary)
                .frame(width: 24, height: 24)
                .background(Circle().fill(AppDesign.surfaceSecondary.opacity(0.8)))
            }
            .buttonStyle(.plain)
            .accessibilityLabel("清空搜索内容")
          }
        }
        .padding(.horizontal, 16)
        .frame(maxWidth: .infinity)
        .frame(height: 48)
        .liquidGlassCapsule(interactive: true)
        .liquidGlassID("search-field", in: glassNS)

        if isExpanded {
          Button {
            withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
              text = ""
              focused = false
            }
          } label: {
            KubaiLineIcon(.xmark, size: 18, strokeWidth: 2.2)
              .foregroundStyle(AppDesign.ink)
              .frame(width: 48, height: 48)
              .contentShape(Circle())
          }
          .buttonStyle(.plain)
          .liquidGlassCircle(interactive: true)
          .liquidGlassID("search-clear", in: glassNS)
          .transition(.scale(scale: 0.72).combined(with: .opacity))
          .accessibilityLabel("关闭搜索")
        }
      }
    }
    .padding(.horizontal, AppDesign.Space.page)
    .padding(.bottom, 10)
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion), value: isExpanded)
  }
}

// MARK: - Inline Expandable Top Search Bar (Settings Root — Zero DisplayMode Twitch)

/// Single-container header bar for Settings root: keeps the large title height stable
/// and morphs the right circular search button leftward in-place into an active search capsule + adjacent `×`.
struct InlineSettingsHeaderBar: View {
  let title: String
  @Binding var searchOpen: Bool
  @Binding var searchQuery: String
  let searchPlaceholder: String

  @FocusState private var focused: Bool
  @Namespace private var searchNS
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      HStack(spacing: 10) {
        if !searchOpen {
          Text(title)
            .font(.largeTitle.weight(.bold))
            .foregroundStyle(AppDesign.ink)
            .lineLimit(1)
            .transition(.opacity.combined(with: .move(edge: .leading)))
        }

        Spacer(minLength: 0)

        LiquidGlassGroup(spacing: 8) {
          HStack(spacing: 8) {
            if searchOpen {
              HStack(spacing: 8) {
                KubaiLineIcon(.search, size: 17, strokeWidth: 1.9)
                  .foregroundStyle(AppDesign.inkSecondary)

                TextField(searchPlaceholder, text: $searchQuery)
                  .textFieldStyle(.plain)
                  .font(.subheadline)
                  .foregroundStyle(AppDesign.ink)
                  .focused($focused)
                  .submitLabel(.search)

                if !searchQuery.isEmpty {
                  Button {
                    searchQuery = ""
                  } label: {
                    KubaiLineIcon(.xmark, size: 11, strokeWidth: 2.4)
                      .foregroundStyle(AppDesign.inkSecondary)
                      .frame(width: 22, height: 22)
                      .background(Circle().fill(AppDesign.surfaceSecondary))
                  }
                  .buttonStyle(.plain)
                  .accessibilityLabel("清空")
                }
              }
              .padding(.horizontal, 14)
              .frame(maxWidth: .infinity)
              .frame(height: 44)
              .liquidGlassCapsule(interactive: true)
              .liquidGlassID("settings-search-morph", in: searchNS)
              .transition(.scale(scale: 0.86, anchor: .trailing).combined(with: .opacity))

              Button {
                AppHaptics.selection()
                closeSearch()
              } label: {
                KubaiLineIcon(.xmark, size: 18, strokeWidth: 2.2)
                  .foregroundStyle(AppDesign.ink)
                  .frame(width: 44, height: 44)
                  .contentShape(Circle())
              }
              .buttonStyle(.plain)
              .liquidGlassCircle(interactive: true)
              .liquidGlassID("settings-search-close", in: searchNS)
              .transition(.scale(scale: 0.72).combined(with: .opacity))
              .accessibilityLabel("关闭搜索")
            } else {
              Button {
                AppHaptics.selection()
                openSearch()
              } label: {
                KubaiLineIcon(.search, size: 19, strokeWidth: 1.9)
                  .foregroundStyle(AppDesign.ink)
                  .frame(width: 44, height: 44)
                  .contentShape(Circle())
              }
              .buttonStyle(.plain)
              .liquidGlassCircle(interactive: true)
              .liquidGlassID("settings-search-morph", in: searchNS)
              .accessibilityLabel("搜索设置")
            }
          }
        }
      }
      .frame(minHeight: 44)
    }
    .padding(.top, 4)
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion), value: searchOpen)
  }

  private func openSearch() {
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
      searchOpen = true
    }
    Task { @MainActor in
      try? await Task.sleep(for: .milliseconds(60))
      focused = true
    }
  }

  private func closeSearch() {
    focused = false
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
      searchQuery = ""
      searchOpen = false
    }
  }
}

/// Kept for compatibility with any views still referencing `TopLiquidSearchField`.
struct TopLiquidSearchField: View {
  @Binding var text: String
  let placeholder: String
  let onClose: () -> Void
  @FocusState private var focused: Bool
  @Namespace private var glassNS

  var body: some View {
    LiquidGlassGroup(spacing: 8) {
      HStack(spacing: 8) {
        HStack(spacing: 8) {
          KubaiLineIcon(.search, size: 16, strokeWidth: 1.9)
            .foregroundStyle(AppDesign.inkSecondary)
          TextField(placeholder, text: $text)
            .textFieldStyle(.plain)
            .font(.subheadline)
            .foregroundStyle(AppDesign.ink)
            .focused($focused)
          if !text.isEmpty {
            Button { text = "" } label: {
              KubaiLineIcon(.xmark, size: 11, strokeWidth: 2.3)
                .foregroundStyle(AppDesign.inkSecondary)
                .frame(width: 22, height: 22)
                .background(Circle().fill(AppDesign.surfaceSecondary))
            }
            .buttonStyle(.plain)
          }
        }
        .padding(.horizontal, 14)
        .frame(height: 44)
        .liquidGlassCapsule(interactive: true)
        .liquidGlassID("top-search-bar", in: glassNS)

        Button {
          text = ""
          focused = false
          onClose()
        } label: {
          KubaiLineIcon(.xmark, size: 18, strokeWidth: 2.2)
            .foregroundStyle(AppDesign.ink)
            .frame(width: 44, height: 44)
            .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .liquidGlassCircle(interactive: true)
        .liquidGlassID("top-search-close", in: glassNS)
        .accessibilityLabel("关闭搜索")
      }
    }
    .onAppear { focused = true }
  }
}

// MARK: - Sliding Segmented Control (Flat / Glass Pill)

struct SlidingSegmentPicker<Option: Hashable & Identifiable>: View {
  let options: [Option]
  @Binding var selection: Option
  let title: (Option) -> String
  @Namespace private var pillNS
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    HStack(spacing: 4) {
      ForEach(options) { option in
        let selected = option == selection
        Button {
          AppHaptics.selection()
          withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
            selection = option
          }
        } label: {
          Text(title(option))
            .font(.subheadline.weight(selected ? .semibold : .medium))
            .foregroundStyle(selected ? AppDesign.ink : AppDesign.inkSecondary)
            .frame(maxWidth: .infinity)
            .frame(height: 36)
            .background {
              if selected {
                Capsule()
                  .fill(AppDesign.surface)
                  .overlay(Capsule().strokeBorder(AppDesign.cardBorder, lineWidth: 0.5))
                  .matchedGeometryEffect(id: "segment-pill", in: pillNS)
              }
            }
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
      }
    }
    .padding(4)
    .background(Capsule().fill(AppDesign.surfaceSecondary.opacity(0.75)))
  }
}

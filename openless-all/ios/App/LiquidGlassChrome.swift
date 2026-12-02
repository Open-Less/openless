import SwiftUI

// MARK: - Apple Liquid Glass Modifiers (iOS 26+ Native, iOS 16–25 Material Fallback)

/// Applies Apple's native Liquid Glass material on iOS 26+ for navigation and control surfaces,
/// and degrades cleanly to ultra-thin material with a hairline border on iOS 16–25.
/// Per Apple HIG, use ONLY on navigation/control chrome (bars, floating pills, FABs, menus, toasts),
/// NEVER on content cards or list backgrounds.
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
  let systemName: String
  var accessibilityLabel: LocalizedStringKey
  var foreground: Color = AppDesign.ink
  var tint: Color? = nil
  var size: CGFloat = 44
  let action: () -> Void

  var body: some View {
    Button {
      AppHaptics.selection()
      action()
    } label: {
      Image(systemName: systemName)
        .font(.system(size: 17, weight: .semibold))
        .foregroundStyle(foreground)
        .frame(width: size, height: size)
        .contentShape(Circle())
    }
    .buttonStyle(.plain)
    .liquidGlassCircle(interactive: true, tint: tint)
    .accessibilityLabel(Text(accessibilityLabel))
  }
}

// MARK: - Bottom 48pt Floating Liquid Glass Search Bar (L2 Task Pages)

/// Floating 48pt Liquid Glass search bar pinned at the bottom of L2 search-task pages
/// (History, Style Market, Translation). Morphs cleanly to reveal a circular clear button.
struct FloatingLiquidSearchBar: View {
  @Binding var text: String
  let placeholder: LocalizedStringKey
  var onSubmit: (() -> Void)? = nil
  @FocusState private var focused: Bool
  @Namespace private var glassNS
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    LiquidGlassGroup(spacing: 10) {
      HStack(spacing: 10) {
        HStack(spacing: 8) {
          Image(systemName: "magnifyingglass")
            .font(.system(size: 16, weight: .medium))
            .foregroundStyle(AppDesign.inkSecondary)

          TextField(placeholder, text: $text)
            .textFieldStyle(.plain)
            .font(.callout)
            .foregroundStyle(AppDesign.ink)
            .submitLabel(.search)
            .focused($focused)
            .onSubmit { onSubmit?() }

          if !text.isEmpty {
            Button {
              withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
                text = ""
              }
            } label: {
              Image(systemName: "xmark.circle.fill")
                .font(.system(size: 16))
                .foregroundStyle(AppDesign.inkTertiary)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Text("清除"))
          }
        }
        .padding(.horizontal, 16)
        .frame(height: 48)
        .liquidGlassCapsule(interactive: true)
        .liquidGlassID("search-field", in: glassNS)

        if focused || !text.isEmpty {
          Button {
            withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
              text = ""
              focused = false
            }
          } label: {
            Image(systemName: "xmark")
              .font(.system(size: 15, weight: .semibold))
              .foregroundStyle(AppDesign.ink)
              .frame(width: 48, height: 48)
              .contentShape(Circle())
          }
          .buttonStyle(.plain)
          .liquidGlassCircle(interactive: true)
          .liquidGlassID("search-clear", in: glassNS)
          .transition(reduceMotion ? .opacity : .scale.combined(with: .opacity))
          .accessibilityLabel(Text("关闭搜索"))
        }
      }
    }
    .padding(.horizontal, AppDesign.Space.page)
    .padding(.bottom, 10)
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion), value: focused)
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion), value: text.isEmpty)
  }
}

// MARK: - Inline Expandable Top Search Bar (Settings Root)

struct TopLiquidSearchField: View {
  @Binding var text: String
  let placeholder: LocalizedStringKey
  let onClose: () -> Void
  @FocusState private var focused: Bool
  @Namespace private var glassNS

  var body: some View {
    LiquidGlassGroup(spacing: 8) {
      HStack(spacing: 8) {
        HStack(spacing: 8) {
          Image(systemName: "magnifyingglass")
            .font(.system(size: 15, weight: .medium))
            .foregroundStyle(AppDesign.inkSecondary)
          TextField(placeholder, text: $text)
            .textFieldStyle(.plain)
            .font(.subheadline)
            .foregroundStyle(AppDesign.ink)
            .focused($focused)
          if !text.isEmpty {
            Button {
              text = ""
            } label: {
              Image(systemName: "xmark.circle.fill")
                .font(.system(size: 15))
                .foregroundStyle(AppDesign.inkTertiary)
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
          Image(systemName: "xmark")
            .font(.system(size: 15, weight: .semibold))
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
  let title: (Option) -> LocalizedStringKey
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
            .multilineTextAlignment(.center)
            .padding(.vertical, 5)
            .frame(minHeight: 36)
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
        .accessibilityAddTraits(selected ? .isSelected : [])
      }
    }
    .padding(4)
    .background(Capsule().fill(AppDesign.surfaceSecondary.opacity(0.75)))
  }
}

/// Use the system toolbar's glass for native items, and only add a fallback
/// surface when the same control is rendered outside the system toolbar.
struct ToolbarSymbol: View {
  let name: String
  let label: LocalizedStringKey
  var color = AppDesign.ink

  var body: some View {
    Label {
      Text(label)
    } icon: {
      Image(systemName: name)
    }
    .labelStyle(.iconOnly)
    .font(.system(size: 17, weight: .semibold))
    .foregroundStyle(color)
  }
}

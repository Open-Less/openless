import SwiftUI
import UIKit

// MARK: - Liquid Glass Material Surface (iOS 26 Native + Pre-iOS 26 Fallback)

struct LiquidGlassSurfaceModifier<S: InsettableShape>: ViewModifier {
  let shape: S
  let interactive: Bool
  @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
  @Environment(\.colorScheme) private var colorScheme

  func body(content: Content) -> some View {
    if reduceTransparency {
      content
        .background(AppDesign.surface, in: shape)
        .overlay(shape.strokeBorder(AppDesign.separator, lineWidth: 0.75))
    } else if #available(iOS 26.0, *) {
      if interactive {
        content.glassEffect(.regular.interactive(), in: shape)
      } else {
        content.glassEffect(.regular, in: shape)
      }
    } else {
      content
        .background(.regularMaterial, in: shape)
        .overlay(
          shape.fill(
            LinearGradient(
              colors: [
                Color.white.opacity(colorScheme == .dark ? 0.14 : 0.45),
                Color.clear,
              ],
              startPoint: .topLeading,
              endPoint: .bottomTrailing
            )
          )
          .allowsHitTesting(false)
        )
        .overlay(
          shape.strokeBorder(
            Color.white.opacity(colorScheme == .dark ? 0.16 : 0.72),
            lineWidth: 0.75
          )
          .allowsHitTesting(false)
        )
        .shadow(
          color: Color.black.opacity(colorScheme == .dark ? 0.42 : 0.10),
          radius: colorScheme == .dark ? 14 : 10,
          x: 0,
          y: 4
        )
    }
  }
}

extension View {
  func liquidGlass<S: InsettableShape>(in shape: S, interactive: Bool = false) -> some View {
    modifier(LiquidGlassSurfaceModifier(shape: shape, interactive: interactive))
  }
}

// MARK: - Liquid Glass Floating Controls

/// On-demand UIView global frame reader with zero per-scroll-frame SwiftUI state mutations (#18).
@MainActor
final class ViewFrameBox {
  weak var view: UIView?
  var globalFrame: CGRect {
    guard let view, let window = view.window else { return .zero }
    return view.convert(view.bounds, to: window)
  }
}

struct FrameCaptureAnchor: UIViewRepresentable {
  let box: ViewFrameBox
  func makeUIView(context: Context) -> UIView {
    let view = UIView(frame: .zero)
    view.isUserInteractionEnabled = false
    view.backgroundColor = .clear
    box.view = view
    return view
  }
  func updateUIView(_ uiView: UIView, context: Context) {
    box.view = uiView
  }
}

struct LiquidGlassCircleButton: View {
  let icon: KubaiIconName
  var size: CGFloat = 44
  var iconSize: CGFloat = 20
  var strokeWidth: CGFloat = 1.9
  var tint: Color = .primary
  var secondaryTint: Color? = nil
  var primaryFill: Bool = false
  var disabled: Bool = false
  var label: String
  var identifier: String? = nil
  let action: () -> Void

  @State private var frameBox = ViewFrameBox()
  @State private var iconTrigger: Int = 0
  var onTapWithAnchor: ((CGRect) -> Void)? = nil

  init(
    icon: KubaiIconName,
    size: CGFloat = 44,
    iconSize: CGFloat = 20,
    strokeWidth: CGFloat = 1.9,
    tint: Color = .primary,
    secondaryTint: Color? = nil,
    primaryFill: Bool = false,
    disabled: Bool = false,
    label: String,
    identifier: String? = nil,
    action: @escaping () -> Void
  ) {
    self.icon = icon
    self.size = size
    self.iconSize = iconSize
    self.strokeWidth = strokeWidth
    self.tint = tint
    self.secondaryTint = secondaryTint
    self.primaryFill = primaryFill
    self.disabled = disabled
    self.label = label
    self.identifier = identifier
    self.action = action
    self.onTapWithAnchor = nil
  }

  init(
    icon: KubaiIconName,
    size: CGFloat = 44,
    iconSize: CGFloat = 20,
    strokeWidth: CGFloat = 1.9,
    tint: Color = .primary,
    secondaryTint: Color? = nil,
    disabled: Bool = false,
    label: String,
    identifier: String? = nil,
    onTapWithAnchor: @escaping (CGRect) -> Void
  ) {
    self.icon = icon
    self.size = size
    self.iconSize = iconSize
    self.strokeWidth = strokeWidth
    self.tint = tint
    self.secondaryTint = secondaryTint
    self.primaryFill = false
    self.disabled = disabled
    self.label = label
    self.identifier = identifier
    self.action = {}
    self.onTapWithAnchor = onTapWithAnchor
  }

  var body: some View {
    Button {
      iconTrigger &+= 1
      if let onTapWithAnchor {
        onTapWithAnchor(frameBox.globalFrame)
      } else {
        action()
      }
    } label: {
      Group {
        if primaryFill {
          KubaiIconView(icon, size: iconSize, strokeWidth: strokeWidth, color: .white, trigger: iconTrigger)
            .frame(width: size, height: size)
            .background(AppDesign.accent, in: Circle())
            .shadow(color: AppDesign.accent.opacity(0.28), radius: 8, x: 0, y: 3)
        } else {
          KubaiIconView(icon, size: iconSize, strokeWidth: strokeWidth, color: tint, secondaryColor: secondaryTint, trigger: iconTrigger)
            .frame(width: size, height: size)
            .liquidGlass(in: Circle(), interactive: true)
        }
      }
      .frame(minWidth: 44, minHeight: 44)
      .contentShape(Circle())
    }
    .buttonStyle(PressFeedbackStyle(scale: 0.92))
    .disabled(disabled)
    .opacity(disabled ? 0.45 : 1)
    .background {
      if onTapWithAnchor != nil {
        FrameCaptureAnchor(box: frameBox)
      }
    }
    .accessibilityLabel(LocalizedStringKey(label))
    .accessibilityIdentifier(identifier ?? label)
  }
}

struct LiquidGlassBackButton: View {
  @Environment(\.dismiss) private var dismiss
  var action: (() -> Void)? = nil

  var body: some View {
    LiquidGlassCircleButton(
      icon: .chevL,
      size: 44,
      iconSize: 20,
      strokeWidth: 2.1,
      tint: .primary,
      label: "返回",
      identifier: "navBackButton"
    ) {
      if let action { action() } else { dismiss() }
    }
  }
}

/// Top-right 44pt Liquid Glass close/back button for card-expanded fullscreen pages (#16).
struct LiquidGlassCloseButton: View {
  @Environment(\.dismiss) private var dismiss
  var action: (() -> Void)? = nil

  var body: some View {
    LiquidGlassCircleButton(
      icon: .xmark,
      size: 44,
      iconSize: 19,
      strokeWidth: 2.2,
      tint: .primary,
      label: "返回",
      identifier: "navCloseButton"
    ) {
      if let action { action() } else { dismiss() }
    }
  }
}

struct LiquidGlassNavCapsule<Content: View>: View {
  @ViewBuilder var content: Content
  var body: some View {
    HStack(spacing: 4) {
      content
    }
    .padding(.horizontal, 8)
    .frame(height: 44)
    .liquidGlass(in: Capsule(), interactive: true)
  }
}

/// Official iOS 26 Photos-style top-right Liquid Glass `···` dropdown menu button (Part I).
/// Uses native SwiftUI `Menu` on iOS 26+ for authentic 44pt circle -> droplet -> 250pt top-aligned
/// Liquid Glass menu morph with zero background dimming scrim, and falls back to `DialogAPI.shared.menu` on older iOS.
struct PhotosLiquidGlassMenuButton: View {
  let icon: KubaiIconName
  let label: String
  var identifier: String? = nil
  var tint: Color = .primary
  var insideToolbar: Bool = false
  let items: [DialogAPI.MenuItem]

  @State private var triggerCount = 0

  init(
    icon: KubaiIconName = .more,
    label: String,
    identifier: String? = nil,
    tint: Color = .primary,
    insideToolbar: Bool = false,
    items: [DialogAPI.MenuItem]
  ) {
    self.icon = icon
    self.label = label
    self.identifier = identifier
    self.tint = tint
    self.insideToolbar = insideToolbar
    self.items = items
  }

  var body: some View {
    if #available(iOS 26.0, *) {
      Menu {
        menuSections
      } label: {
        if insideToolbar {
          Image(uiImage: KubaiIconView.uiImage(
            icon,
            size: 22,
            strokeWidth: 2.0,
            color: UIColor(tint),
            renderingMode: .alwaysTemplate
          ))
        } else {
          KubaiIconView(icon, size: 20, strokeWidth: 1.9, color: tint, trigger: triggerCount)
            .frame(width: 44, height: 44)
            .liquidGlass(in: Circle(), interactive: true)
            .contentShape(Circle())
        }
      }
      .accessibilityLabel(LocalizedStringKey(label))
      .accessibilityIdentifier(identifier ?? label)
    } else {
      LiquidGlassCircleButton(
        icon: icon,
        size: insideToolbar ? 38 : 44,
        iconSize: 20,
        strokeWidth: 1.9,
        tint: tint,
        label: label,
        identifier: identifier
      ) { rect in
        DialogAPI.shared.menu(
          identifier ?? label,
          anchor: rect,
          origin: .topTrailing,
          width: 250,
          items: items
        )
      }
    }
  }

  @ViewBuilder
  private var menuSections: some View {
    let groups = splitGroups(items)
    ForEach(Array(groups.enumerated()), id: \.offset) { _, group in
      Section {
        ForEach(group) { item in
          Button(role: item.destructive ? .destructive : nil) {
            triggerCount &+= 1
            InterfaceFeedback.selectionChanged(enabled: true)
            item.action()
          } label: {
            if item.selected {
              Label(LocalizedStringKey(item.title), systemImage: "checkmark")
            } else if let icon = item.icon {
              Label(LocalizedStringKey(item.title), systemImage: icon.fallbackSymbol)
            } else {
              Text(LocalizedStringKey(item.title))
            }
          }
          .disabled(item.disabled)
        }
      }
    }
  }

  private func splitGroups(_ list: [DialogAPI.MenuItem]) -> [[DialogAPI.MenuItem]] {
    var result: [[DialogAPI.MenuItem]] = []
    var current: [DialogAPI.MenuItem] = []
    for item in list {
      if item.dividerBefore && !current.isEmpty {
        result.append(current)
        current = []
      }
      current.append(item)
    }
    if !current.isEmpty { result.append(current) }
    return result
  }
}

/// Shared top-right ToolbarItem icon button rendering an exact 44x44pt circular Liquid Glass
/// button on iOS 26+ (avoiding oval stretching from custom SwiftUI frame wrappers).
struct TopBarCircleButton: View {
  let icon: KubaiIconName
  var iconSize: CGFloat = 22
  var strokeWidth: CGFloat = 2.0
  var tint: Color = .primary
  var secondaryTint: Color? = nil
  var disabled: Bool = false
  let label: String
  var identifier: String? = nil
  let action: () -> Void

  var body: some View {
    if #available(iOS 26.0, *) {
      Button(action: action) {
        if let secondaryTint {
          Image(uiImage: KubaiIconView.uiImage(
            icon,
            size: iconSize,
            strokeWidth: strokeWidth,
            color: UIColor(tint),
            secondaryColor: UIColor(secondaryTint),
            renderingMode: .alwaysOriginal
          ))
        } else {
          Image(uiImage: KubaiIconView.uiImage(
            icon,
            size: iconSize,
            strokeWidth: strokeWidth,
            color: UIColor(tint),
            renderingMode: .alwaysTemplate
          ))
        }
      }
      .tint(tint)
      .disabled(disabled)
      .accessibilityLabel(LocalizedStringKey(label))
      .accessibilityIdentifier(identifier ?? label)
    } else {
      LiquidGlassCircleButton(
        icon: icon,
        size: 38,
        iconSize: iconSize,
        strokeWidth: strokeWidth,
        tint: tint,
        secondaryTint: secondaryTint,
        disabled: disabled,
        label: label,
        identifier: identifier,
        action: action
      )
    }
  }
}

/// iOS 26 Settings-style top-right edit toggle button:
/// - Inactive (`editing == false`): Liquid Glass capsule displaying `"编辑"` (`Edit`).
/// - Active (`editing == true`): solid iOS blue circular button (`AppDesign.accent`) with a crisp white checkmark.
struct TopBarEditToggleButton: View {
  let editing: Bool
  var disabled: Bool = false
  var identifier: String? = nil
  let action: () -> Void

  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var checkTrigger = 0

  var body: some View {
    Button {
      if !editing {
        checkTrigger &+= 1
      }
      action()
    } label: {
      ZStack {
        if editing {
          KubaiIconView(.check, size: 17, strokeWidth: 2.6, color: .white, trigger: checkTrigger)
            .frame(width: 38, height: 38)
            .background(AppDesign.accent, in: Circle())
            .shadow(color: AppDesign.accent.opacity(0.28), radius: 8, x: 0, y: 3)
            .transition(reduceMotion ? .opacity : .scale(scale: 0.78).combined(with: .opacity))
        } else {
          Text("编辑")
            .font(.body.weight(.medium))
            .foregroundStyle(.primary)
            .lineLimit(1)
            .fixedSize(horizontal: true, vertical: false)
            .padding(.horizontal, 16)
            .frame(minHeight: 38)
            .liquidGlass(in: Capsule(), interactive: true)
            .transition(reduceMotion ? .opacity : .scale(scale: 0.90).combined(with: .opacity))
        }
      }
      .frame(minWidth: 44, minHeight: 44)
      .contentShape(Capsule())
      .animation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion), value: editing)
    }
    .buttonStyle(PressFeedbackStyle(scale: 0.92))
    .disabled(disabled)
    .opacity(disabled ? 0.42 : 1)
    .accessibilityLabel(LocalizedStringKey(editing ? "完成" : "编辑"))
    .accessibilityIdentifier(identifier ?? (editing ? "doneEditing" : "editToggle"))
  }
}

// MARK: - Subpage Top Navigation Bar (Consistent Liquid Glass Header)

/// Subpage title. Pages pushed on a NavigationStack get the system navigation bar: a large
/// title at the top-left that collapses to a centered inline title on scroll, the native
/// back button and the native edge swipe, exactly like iOS Settings. Only pages that are not
/// pushed (they pass `onBack`) draw the custom centered bar.
struct LiquidGlassSubpageNavBar<Trailing: View>: View {
  let title: String
  var onBack: (() -> Void)? = nil
  var hasTrailing = true
  @ViewBuilder var trailing: Trailing

  init(title: String, @ViewBuilder trailing: () -> Trailing) {
    self.title = title
    self.onBack = nil
    self.trailing = trailing()
  }

  init(title: String, onBack: @escaping () -> Void, @ViewBuilder trailing: () -> Trailing) {
    self.title = title
    self.onBack = onBack
    self.trailing = trailing()
  }

  var body: some View {
    if onBack == nil {
      nativeTitle
    } else {
      customBar
    }
  }

  @ViewBuilder private var nativeTitle: some View {
    let anchor = Color.clear
      .frame(height: 0)
      .navigationTitle(LocalizedStringKey(title))
      .navigationBarTitleDisplayMode(.large)
    if hasTrailing {
      if #available(iOS 26.0, *) {
        anchor.toolbar {
          ToolbarItem(placement: .topBarTrailing) { trailing }
            .sharedBackgroundVisibility(.hidden)
        }
      } else {
        anchor.toolbar {
          ToolbarItem(placement: .topBarTrailing) { trailing }
        }
      }
    } else {
      anchor
    }
  }

  private var customBar: some View {
    HStack(spacing: 8) {
      LiquidGlassBackButton(action: onBack)
      Spacer(minLength: 4)
      trailing
    }
    .overlay {
      Text(LocalizedStringKey(title))
        .font(.system(size: 17, weight: .semibold))
        .lineLimit(1)
        .truncationMode(.tail)
        .padding(.horizontal, 56)
        .allowsHitTesting(false)
    }
    .frame(height: 44)
    .padding(.horizontal, 14)
    .padding(.vertical, 4)
    .background(
      LinearGradient(
        colors: [AppDesign.canvas, AppDesign.canvas.opacity(0.92), AppDesign.canvas.opacity(0)],
        startPoint: .top,
        endPoint: .bottom
      )
      .ignoresSafeArea(edges: .top)
    )
  }
}

extension LiquidGlassSubpageNavBar where Trailing == EmptyView {
  init(title: String, onBack: (() -> Void)? = nil) {
    self.title = title
    self.onBack = onBack
    self.hasTrailing = false
    self.trailing = EmptyView()
  }
}

/// Top navigation bar for card-expanded fullscreen pages (#3, #16):
/// Places a 44pt Liquid Glass close button at top-right while keeping left-to-right swipe & pull-down zoom return.
struct LiquidGlassCardExpandNavBar<Leading: View>: View {
  let title: String
  var onClose: (() -> Void)? = nil
  @ViewBuilder var leading: Leading

  init(title: String, onClose: (() -> Void)? = nil, @ViewBuilder leading: () -> Leading) {
    self.title = title
    self.onClose = onClose
    self.leading = leading()
  }

  var body: some View {
    HStack(spacing: 8) {
      leading
      Spacer(minLength: 4)
      LiquidGlassCloseButton(action: onClose)
    }
    .overlay {
      Text(LocalizedStringKey(title))
        .font(.system(size: 17, weight: .semibold))
        .lineLimit(1)
        .truncationMode(.tail)
        .padding(.horizontal, 56)
        .allowsHitTesting(false)
    }
    .frame(height: 44)
    .padding(.horizontal, AppDesign.Space.page)
    .padding(.vertical, 6)
    .background(
      LinearGradient(
        colors: [AppDesign.canvas, AppDesign.canvas.opacity(0.92), AppDesign.canvas.opacity(0)],
        startPoint: .top,
        endPoint: .bottom
      )
      .ignoresSafeArea(edges: .top)
    )
  }
}

extension LiquidGlassCardExpandNavBar where Leading == EmptyView {
  init(title: String, onClose: (() -> Void)? = nil) {
    self.title = title
    self.onClose = onClose
    self.leading = EmptyView()
  }
}

extension View {
  /// Marks a card or circular FAB as the spatial origin for iOS 18+ zoom expansion (#3, #4, #8).
  @ViewBuilder
  func matchedCardSource(id: String, in namespace: Namespace.ID, isCircle: Bool = false) -> some View {
    if #available(iOS 18.0, *) {
      if isCircle {
        self.matchedTransitionSource(id: id, in: namespace) { source in
          source.clipShape(RoundedRectangle(cornerRadius: 22, style: .circular))
        }
      } else {
        self.matchedTransitionSource(id: id, in: namespace) { source in
          source.clipShape(RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous))
        }
      }
    } else {
      self
    }
  }

  /// Applies native iOS 18+ zoom transition from card rect to fullscreen, with both swipe-back and pull-down return (#3, #16).
  @ViewBuilder
  func cardZoomNavigationTransition(sourceID: String, in namespace: Namespace.ID) -> some View {
    if #available(iOS 18.0, *) {
      self.navigationTransition(.zoom(sourceID: sourceID, in: namespace))
    } else {
      self.background(InteractivePopEnabler().frame(width: 0, height: 0))
    }
  }
}

// MARK: - Collapsible 34pt Large Title + Aligned Top-Right Action Bar (History & Vocabulary 0pt Parity)

struct CollapsibleLargeTitleBar<Trailing: View>: View {
  let title: String
  let scrollOffset: CGFloat
  @ViewBuilder var trailing: Trailing

  private var collapseProgress: CGFloat {
    let clamped = min(max((scrollOffset - 8) / 36.0, 0), 1)
    return clamped
  }

  var body: some View {
    HStack(spacing: 8) {
      Color.clear.frame(width: 44, height: 44)
      Spacer(minLength: 4)
      trailing
    }
    .overlay {
      Text(LocalizedStringKey(title))
        .font(.system(size: 17, weight: .semibold))
        .lineLimit(1)
        .opacity(collapseProgress)
        .scaleEffect(0.96 + 0.04 * collapseProgress)
        .allowsHitTesting(false)
    }
    .frame(height: 44)
    .padding(.horizontal, 14)
    .padding(.vertical, 4)
    .background(
      AppDesign.canvas
        .opacity(collapseProgress > 0.15 ? 0.94 : 0.0)
        .ignoresSafeArea(edges: .top)
    )
    .overlay(alignment: .bottom) {
      Rectangle()
        .fill(AppDesign.outline)
        .frame(height: 0.5)
        .opacity(collapseProgress > 0.7 ? 1 : 0)
    }
  }
}

struct CollapsibleLargeTitleText: View {
  let title: String
  let scrollOffset: CGFloat

  private var progress: CGFloat {
    min(max(scrollOffset / 40.0, 0), 1)
  }

  var body: some View {
    Text(LocalizedStringKey(title))
      .font(.system(size: 34, weight: .bold))
      .tracking(-0.4)
      .opacity(1.0 - progress)
      .scaleEffect(1.0 - 0.06 * progress, anchor: .leading)
      .accessibilityAddTraits(.isHeader)
  }
}

struct ScrollOffsetPreferenceKey: PreferenceKey {
  nonisolated(unsafe) static var defaultValue: CGFloat = 0
  static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
    value = nextValue()
  }
}

struct ScrollOffsetTracker: View {
  let coordinateSpace: String
  var body: some View {
    GeometryReader { proxy in
      Color.clear.preference(
        key: ScrollOffsetPreferenceKey.self,
        value: -proxy.frame(in: .named(coordinateSpace)).minY
      )
    }
    .frame(height: 0)
  }
}

// MARK: - Floating Liquid Glass Bottom Controls (Single-Container Trigger-Origin Morph, #8)

struct FloatingBottomSearchBar: View {
  @Binding var text: String
  @Binding var isOpen: Bool
  let placeholder: String
  let searchIdentifier: String
  let buttonIdentifier: String
  var leadingButtonIcon: KubaiIconName? = nil
  var leadingButtonLabel: String = ""
  var leadingButtonIdentifier: String = ""
  var leadingButtonDisabled: Bool = false
  var leadingZoomSourceID: String? = nil
  var leadingZoomNamespace: Namespace.ID? = nil
  var onLeadingTap: (() -> Void)? = nil
  var onKeyboardEditingChanged: ((Bool) -> Void)? = nil
  var hapticsEnabled: Bool = true

  @State private var focused = false
  @State private var searchIconTrigger = 0
  @State private var leadingIconTrigger = 0
  @Namespace private var searchMorphNS
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.productDockClearance) private var dockClearance

  var body: some View {
    barContainer
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 8)
      .padding(.bottom, isOpen ? 10 : (dockClearance + 10))
      .animation(
        ProductMotion.resolve(isOpen ? ProductMotion.move : ProductMotion.exitPanel, reduce: reduceMotion),
        value: isOpen
      )
      .onChange(of: isOpen) { open in
        if !open && focused {
          focused = false
          onKeyboardEditingChanged?(false)
        }
      }
  }

  @ViewBuilder
  private var barContainer: some View {
    if #available(iOS 26.0, *) {
      GlassEffectContainer(spacing: 12) {
        barRow
      }
    } else {
      barRow
    }
  }

  private var barRow: some View {
    HStack(spacing: 12) {
      if let leadingButtonIcon, let onLeadingTap, !isOpen {
        let fab = Button {
          leadingIconTrigger &+= 1
          InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
          onLeadingTap()
        } label: {
          KubaiIconView(leadingButtonIcon, size: 22, strokeWidth: 2.1, color: .primary, trigger: leadingIconTrigger)
            .frame(width: 52, height: 52)
            .liquidGlass(in: Circle(), interactive: true)
        }
        .buttonStyle(PressFeedbackStyle(scale: 0.92))
        .disabled(leadingButtonDisabled)
        .opacity(leadingButtonDisabled ? 0.45 : 1)
        .accessibilityLabel(LocalizedStringKey(leadingButtonLabel))
        .accessibilityIdentifier(leadingButtonIdentifier)
        .transition(.scale(scale: 0.82).combined(with: .opacity))

        if let zoomID = leadingZoomSourceID, let zoomNS = leadingZoomNamespace {
          fab.matchedCardSource(id: zoomID, in: zoomNS, isCircle: true)
        } else {
          fab
        }
      }

      if !isOpen {
        Spacer(minLength: 0)
      }

      Group {
        if isOpen {
          HStack(spacing: 8) {
            KubaiIconView(.search, size: 18, strokeWidth: 1.9, color: AppDesign.ink2, trigger: searchIconTrigger)
              .frame(width: 22, height: 52)

            NativeSearchField(
              text: $text,
              placeholder: placeholder,
              identifier: searchIdentifier,
              focused: focused,
              hideBuiltInIcon: true,
              onEndEditing: {
                focused = false
                onKeyboardEditingChanged?(false)
                if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                  withAnimation(ProductMotion.resolve(ProductMotion.exitPanel, reduce: reduceMotion)) {
                    isOpen = false
                  }
                }
              }
            )
            .frame(height: 44)
            .frame(maxWidth: .infinity)
            .transition(.opacity)

            Button {
              closeSearch()
            } label: {
              KubaiIconView(.xmark, size: 14, strokeWidth: 2.2, color: AppDesign.ink2)
                .frame(width: 30, height: 30)
                .background(AppDesign.surface2.opacity(0.85), in: Circle())
                .frame(width: 40, height: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(PressFeedbackStyle(scale: 0.9))
            .accessibilityLabel("关闭搜索")
            .accessibilityIdentifier(buttonIdentifier + "Close")
            .transition(.opacity)
          }
          .padding(.leading, 14)
          .padding(.trailing, 6)
        } else {
          Button {
            openSearch()
          } label: {
            KubaiIconView(.search, size: 21, strokeWidth: 1.9, color: .primary, trigger: searchIconTrigger)
              .frame(width: 52, height: 52)
              .contentShape(Circle())
          }
          .buttonStyle(PressFeedbackStyle(scale: 0.92))
          .accessibilityLabel(LocalizedStringKey(placeholder))
          .accessibilityIdentifier(buttonIdentifier)
        }
      }
      .frame(width: isOpen ? nil : 52, height: 52)
      .frame(maxWidth: isOpen ? .infinity : 52)
      .background {
        if isOpen {
          Capsule(style: .continuous)
            .fill(colorScheme == .dark ? Color(red: 0.14, green: 0.15, blue: 0.18).opacity(0.90) : Color.white.opacity(0.90))
        }
      }
      .modifier(SearchMorphGlassModifier(isOpen: isOpen, namespace: searchMorphNS))
    }
  }

  private func openSearch() {
    searchIconTrigger &+= 1
    InterfaceFeedback.expansionChanged(enabled: hapticsEnabled)
    withAnimation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)) {
      isOpen = true
      focused = true
    }
    onKeyboardEditingChanged?(true)
  }

  private func closeSearch() {
    searchIconTrigger &+= 1
    InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
    focused = false
    onKeyboardEditingChanged?(false)
    withAnimation(ProductMotion.resolve(ProductMotion.exitPanel, reduce: reduceMotion)) {
      text = ""
      isOpen = false
    }
  }
}

private struct SearchMorphGlassModifier: ViewModifier {
  let isOpen: Bool
  let namespace: Namespace.ID

  func body(content: Content) -> some View {
    if #available(iOS 26.0, *) {
      content
        .liquidGlass(in: Capsule(), interactive: true)
        .glassEffectID("floatingSearchMorph", in: namespace)
    } else {
      content
        .liquidGlass(in: Capsule(), interactive: true)
    }
  }
}

// MARK: - Corner-Origin Morph Menu Overlay (DialogAPI.menu)

struct CornerOriginMenuOverlay: View {
  let menu: DialogAPI.MenuState
  let onDismiss: (UUID) -> Void
  @State private var appeared = false
  @State private var dismissed = false
  @State private var highlightedIndex: Int?
  @Namespace private var highlightNS
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private let itemRowHeight: CGFloat = 44

  var body: some View {
    GeometryReader { screen in
      let globalOrigin = screen.frame(in: .global).origin
      let localAnchor = menu.anchor.offsetBy(dx: -globalOrigin.x, dy: -globalOrigin.y)
      let maxMenuHeight = max(140, screen.size.height - 168)
      let estimatedHeight = min(maxMenuHeight, CGFloat(menu.items.count) * 46 + 16)
      let position = menuPosition(anchor: localAnchor, estimatedHeight: estimatedHeight, in: screen.size)
      let anchorPoint = unitPoint(for: menu.origin)

      ZStack(alignment: .topLeading) {
        Color.clear
          .contentShape(Rectangle())
          .ignoresSafeArea()
          .onTapGesture { dismissAnimated() }

        ScrollView(.vertical, showsIndicators: false) {
          VStack(spacing: 2) {
            ForEach(Array(menu.items.enumerated()), id: \.element.id) { index, item in
              if item.dividerBefore {
                Rectangle()
                  .fill(AppDesign.separator.opacity(0.5))
                  .frame(height: 0.5)
                  .padding(.vertical, 4)
                  .padding(.horizontal, 8)
              }
              Button {
                guard !item.disabled, !dismissed else { return }
                InterfaceFeedback.selectionChanged(enabled: true)
                dismissAnimated()
                DispatchQueue.main.async { item.action() }
              } label: {
                HStack(spacing: 10) {
                  Text(LocalizedStringKey(item.title))
                    .font(.subheadline.weight(item.selected ? .semibold : .regular))
                    .foregroundStyle(item.destructive ? AppDesign.danger : (item.selected ? AppDesign.accent : Color.primary))
                    .lineLimit(2)
                    .multilineTextAlignment(.leading)
                    .fixedSize(horizontal: false, vertical: true)
                  Spacer(minLength: 8)
                  if item.selected {
                    KubaiIconView(.check, size: 14, strokeWidth: 2.4, color: AppDesign.accent)
                  } else if let icon = item.icon {
                    KubaiIconView(icon, size: 15, strokeWidth: 1.85, color: item.destructive ? AppDesign.danger : AppDesign.ink2)
                  }
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 8)
                .frame(minHeight: 42)
                .background {
                  if item.selected || highlightedIndex == index {
                    RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous)
                      .fill(AppDesign.surface2.opacity(0.65))
                      .matchedGeometryEffect(id: "cornerMenuHighlight", in: highlightNS)
                  }
                }
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
              .disabled(item.disabled || dismissed)
              .opacity(item.disabled ? 0.42 : (appeared ? 1 : 0))
              .offset(y: appeared || reduceMotion ? 0 : -4)
              .animation(
                reduceMotion
                  ? ProductMotion.reduced
                  : ProductMotion.settle.delay(0.02 + Double(min(index, 4)) * 0.012),
                value: appeared
              )
            }
          }
          .padding(8)
          .simultaneousGesture(
            DragGesture(minimumDistance: 6)
              .onChanged { value in
                let idx = Int(floor((value.location.y - 8) / itemRowHeight))
                let clamped = menu.items.indices.contains(idx) ? idx : nil
                if highlightedIndex != clamped {
                  if clamped != nil { InterfaceFeedback.selectionChanged(enabled: true) }
                  withAnimation(ProductMotion.resolve(ProductMotion.settle, reduce: reduceMotion)) {
                    highlightedIndex = clamped
                  }
                }
              }
              .onEnded { _ in
                if let idx = highlightedIndex, menu.items.indices.contains(idx) {
                  let item = menu.items[idx]
                  if !item.disabled && !dismissed {
                    InterfaceFeedback.selectionChanged(enabled: true)
                    dismissAnimated()
                    DispatchQueue.main.async { item.action() }
                  }
                }
                highlightedIndex = nil
              }
          )
        }
        .frame(width: min(menu.width, max(180, screen.size.width - 32)))
        .frame(maxHeight: maxMenuHeight)
        .fixedSize(horizontal: false, vertical: true)
        .liquidGlass(in: RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous))
        .scaleEffect(appeared || reduceMotion ? 1.0 : 0.72, anchor: anchorPoint)
        .opacity(appeared ? 1 : 0)
        .position(position)
      }
      .allowsHitTesting(!dismissed)
      .accessibilityHidden(dismissed)
    }
    .onAppear {
      withAnimation(ProductMotion.resolve(ProductMotion.enterPanel, reduce: reduceMotion)) {
        appeared = true
      }
    }
  }

  private func dismissAnimated() {
    guard !dismissed else { return }
    dismissed = true
    let id = menu.id
    withAnimation(ProductMotion.resolve(ProductMotion.exit, reduce: reduceMotion)) {
      appeared = false
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + (reduceMotion ? ProductMotion.durationReduced : ProductMotion.durationSmOut)) {
      onDismiss(id)
    }
  }

  private func unitPoint(for origin: DialogAPI.MenuOrigin) -> UnitPoint {
    switch origin {
    case .topTrailing: .topTrailing
    case .topLeading: .topLeading
    case .bottomTrailing: .bottomTrailing
    case .bottomLeading: .bottomLeading
    case .center: .center
    }
  }

  private func menuPosition(anchor: CGRect, estimatedHeight: CGFloat, in size: CGSize) -> CGPoint {
    let clampedWidth = min(menu.width, max(180, size.width - 32))
    let margin: CGFloat = 16
    let halfW = clampedWidth / 2
    let halfH = estimatedHeight / 2

    let rawX: CGFloat
    switch menu.origin {
    case .topTrailing, .bottomTrailing:
      rawX = anchor.maxX - halfW
    case .topLeading, .bottomLeading:
      rawX = anchor.minX + halfW
    case .center:
      rawX = anchor.midX
    }

    let rawY: CGFloat
    switch menu.origin {
    case .topTrailing, .topLeading:
      rawY = anchor.maxY + 8 + halfH
    case .bottomTrailing, .bottomLeading:
      rawY = anchor.minY - 8 - halfH
    case .center:
      rawY = anchor.midY
    }

    let clampedX = min(max(rawX, margin + halfW), size.width - margin - halfW)
    let clampedY = min(max(rawY, 64 + halfH), size.height - 100 - halfH)
    return CGPoint(x: clampedX, y: clampedY)
  }
}

// MARK: - Mid-Layer Lifted Card Context Menu (Blurs Content Only; Never Blurs Dock)

struct MidLayerLiftedCardOverlay: View {
  let state: DialogAPI.LiftedContextState
  let dismissing: Bool
  let onDismiss: (UUID) -> Void
  @State private var lifted = false
  @State private var allowBackdropTap = false
  @State private var actionTriggered = false
  @State private var highlightedIndex: Int?
  @Namespace private var liftedHighlightNS
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.colorScheme) private var colorScheme

  var body: some View {
    GeometryReader { geo in
      let localFrame = CGRect(
        x: state.sourceRect.minX - geo.frame(in: .global).minX,
        y: state.sourceRect.minY - geo.frame(in: .global).minY,
        width: state.sourceRect.width,
        height: state.sourceRect.height
      )
      let maxMenuHeight = max(140, geo.size.height - 160)
      let menuHeight = min(maxMenuHeight, CGFloat(state.items.count) * 46 + 20)
      let showAbove = localFrame.maxY + 12 + menuHeight > geo.size.height - 48
      let cardTargetY = showAbove
        ? max(80 + localFrame.height / 2, localFrame.midY - 24)
        : localFrame.midY
      let menuY = showAbove
        ? max(80 + menuHeight / 2, cardTargetY - localFrame.height / 2 - 12 - menuHeight / 2)
        : min(geo.size.height - 48 - menuHeight / 2, cardTargetY + localFrame.height / 2 + 12 + menuHeight / 2)
      let menuWidth: CGFloat = min(244, max(196, geo.size.width - 32))
      let menuX = min(max(localFrame.maxX - menuWidth / 2, 16 + menuWidth / 2), geo.size.width - 16 - menuWidth / 2)

      ZStack(alignment: .topLeading) {
        // iOS Photos-style gradual full-screen dark dimming scrim (no blur), covering dock and background cleanly.
        Rectangle()
          .fill(Color.black.opacity(lifted && !dismissing ? (colorScheme == .dark ? 0.58 : 0.36) : 0.0))
          .ignoresSafeArea()
          .onTapGesture {
            guard allowBackdropTap, !dismissing, !actionTriggered else { return }
            onDismiss(state.id)
          }

        // Lifted opaque card — stays opacity 1 on settle back to prevent ghost flash
        state.cardView
          .frame(width: localFrame.width, height: localFrame.height)
          .scaleEffect(lifted && !dismissing ? 1.025 : 1.0)
          .shadow(
            color: Color.black.opacity(lifted && !dismissing ? 0.18 : 0.0),
            radius: lifted && !dismissing ? 22 : 0,
            x: 0,
            y: lifted && !dismissing ? 10 : 0
          )
          .position(x: localFrame.midX, y: lifted && !dismissing ? cardTargetY : localFrame.midY)
          .allowsHitTesting(false)

        // Floating Liquid Glass action menu with sliding scrub highlight & 25ms item stagger
        ScrollView(.vertical, showsIndicators: false) {
          VStack(spacing: 2) {
            ForEach(Array(state.items.enumerated()), id: \.element.id) { index, item in
              if item.dividerBefore {
                Rectangle()
                  .fill(AppDesign.separator.opacity(0.5))
                  .frame(height: 0.5)
                  .padding(.vertical, 4)
                  .padding(.horizontal, 8)
              }
              Button {
                guard !item.disabled, !dismissing, !actionTriggered else { return }
                actionTriggered = true
                InterfaceFeedback.selectionChanged(enabled: true)
                onDismiss(state.id)
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.16) {
                  item.action()
                }
              } label: {
                HStack(spacing: 10) {
                  Text(LocalizedStringKey(item.title))
                    .font(.subheadline)
                    .foregroundStyle(item.destructive ? AppDesign.danger : Color.primary)
                    .lineLimit(2)
                    .multilineTextAlignment(.leading)
                    .fixedSize(horizontal: false, vertical: true)
                  Spacer(minLength: 8)
                  if let icon = item.icon {
                    KubaiIconView(icon, size: 15, strokeWidth: 1.85, color: item.destructive ? AppDesign.danger : AppDesign.ink2)
                  }
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 8)
                .frame(minHeight: 42)
                .background {
                  if highlightedIndex == index {
                    RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous)
                      .fill(AppDesign.surface2.opacity(0.65))
                      .matchedGeometryEffect(id: "liftedMenuHighlight", in: liftedHighlightNS)
                  }
                }
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
              .disabled(item.disabled || dismissing || actionTriggered)
              .opacity(item.disabled ? 0.42 : (lifted && !dismissing ? 1 : 0))
              .animation(
                reduceMotion
                  ? ProductMotion.reduced
                  : ProductMotion.settle.delay(0.02 + Double(min(index, 4)) * 0.012),
                value: lifted
              )
            }
          }
          .padding(8)
          .simultaneousGesture(
            DragGesture(minimumDistance: 6)
              .onChanged { value in
                let idx = Int(floor((value.location.y - 8) / 44.0))
                let clamped = state.items.indices.contains(idx) ? idx : nil
                if highlightedIndex != clamped {
                  if clamped != nil { InterfaceFeedback.selectionChanged(enabled: true) }
                  withAnimation(ProductMotion.resolve(ProductMotion.settle, reduce: reduceMotion)) {
                    highlightedIndex = clamped
                  }
                }
              }
              .onEnded { _ in
                if let idx = highlightedIndex, state.items.indices.contains(idx) {
                  let item = state.items[idx]
                  if !item.disabled && !dismissing && !actionTriggered {
                    actionTriggered = true
                    InterfaceFeedback.selectionChanged(enabled: true)
                    onDismiss(state.id)
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.16) {
                      item.action()
                    }
                  }
                }
                highlightedIndex = nil
              }
          )
        }
        .frame(width: menuWidth)
        .frame(maxHeight: maxMenuHeight)
        .fixedSize(horizontal: false, vertical: true)
        .liquidGlass(in: RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous))
        .scaleEffect(lifted && !dismissing ? 1.0 : 0.84, anchor: showAbove ? .bottomTrailing : .topTrailing)
        .opacity(lifted && !dismissing ? 1 : 0)
        .position(x: menuX, y: menuY)
      }
      .allowsHitTesting(!dismissing && !actionTriggered)
      .accessibilityHidden(dismissing)
      .animation(ProductMotion.resolve(ProductMotion.enterPanel, reduce: reduceMotion), value: lifted)
      .animation(ProductMotion.resolve(ProductMotion.exitPanel, reduce: reduceMotion), value: dismissing)
    }
    .onAppear {
      lifted = true
      let id = state.id
      // Prevent finger-up synthetic tap right after long press from immediately closing the menu.
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.28) {
        if state.id == id { allowBackdropTap = true }
      }
    }
  }
}

// MARK: - Centered Solid Royal-Blue Undo Pill (#12) & Compact Notice Pill

struct LiquidGlassUndoBar: View {
  let state: DialogAPI.UndoToastState
  let onUndo: () -> Void
  @State private var undoTrigger = 0
  @State private var remaining: CGFloat = 1
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  /// Same shape as `TopConfirmationToastView` (icon, short text), plus the undo action
  /// with a countdown ring showing when the change commits.
  var body: some View {
    HStack(spacing: 8) {
      ZStack {
        RoundedRectangle(cornerRadius: AppDesign.Radius.icon, style: .continuous)
          .fill(AppDesign.success.opacity(0.14))
        KubaiIconView(.check, size: 13, strokeWidth: 2.3, color: AppDesign.success)
      }
      .frame(width: 24, height: 24)

      Text(LocalizedStringKey(state.message))
        .font(.subheadline.weight(.medium))
        .foregroundStyle(.primary)
        .lineLimit(1)
        .truncationMode(.tail)
        .layoutPriority(1)

      if !state.actionTitle.isEmpty {
        Button {
          undoTrigger &+= 1
          InterfaceFeedback.selectionChanged(enabled: true)
          onUndo()
        } label: {
          HStack(spacing: 5) {
            KubaiIconView(.undo, size: 13, strokeWidth: 2.2, color: AppDesign.accent, trigger: undoTrigger)
              .padding(3)
              .overlay {
                Circle()
                  .trim(from: 0, to: remaining)
                  .stroke(AppDesign.accent.opacity(0.7), style: StrokeStyle(lineWidth: 1.5, lineCap: .round))
                  .rotationEffect(.degrees(-90))
                  .opacity(reduceMotion ? 0 : 1)
              }
            Text(LocalizedStringKey(state.actionTitle))
              .font(.subheadline.weight(.semibold))
              .foregroundStyle(AppDesign.accent)
              .lineLimit(1)
              .fixedSize()
          }
          .padding(.horizontal, 10)
          .frame(minHeight: 44)
          .contentShape(Rectangle())
        }
        .buttonStyle(PressFeedbackStyle(scale: 0.93))
        .padding(.trailing, -6)
        .accessibilityLabel(LocalizedStringKey(state.actionTitle))
        .accessibilityHint(LocalizedStringKey(state.message))
        .accessibilityIdentifier("undoToastAction")
      }
    }
    .padding(.leading, 8)
    .padding(.trailing, 14)
    .frame(minHeight: 40)
    .liquidGlass(in: RoundedRectangle(cornerRadius: 16, style: .continuous))
    .shadow(color: Color.black.opacity(0.08), radius: 10, x: 0, y: 4)
    .accessibilityIdentifier("undoToastBar")
    .onAppear { startCountdown() }
    .onChange(of: state.id) { _ in startCountdown() }
  }

  private func startCountdown() {
    var reset = Transaction()
    reset.disablesAnimations = true
    withTransaction(reset) { remaining = 1 }
    guard !reduceMotion else { return }
    // Linear: the ring measures time; it is not moving anything.
    withAnimation(.linear(duration: state.duration)) { remaining = 0 }
  }
}

// MARK: - Prompt Modal View (DialogAPI.prompt)

struct DialogPromptOverlay: View {
  let prompt: DialogAPI.PromptState
  let onDismiss: (UUID) -> Void

  @State private var text = ""
  @State private var saving = false
  @State private var errorMessage: String?
  @FocusState private var focused: Bool
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var validationError: String? { prompt.validate(text) }
  private var canSubmit: Bool {
    !saving && validationError == nil && !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
  }

  var body: some View {
    ZStack {
      Color.black.opacity(0.30)
        .ignoresSafeArea()
        .onTapGesture {
          if !saving { onDismiss(prompt.id) }
        }

      VStack(alignment: .leading, spacing: 18) {
        Text(LocalizedStringKey(prompt.title))
          .font(.title3.weight(.semibold))
          .accessibilityAddTraits(.isHeader)

        TextField(LocalizedStringKey(prompt.placeholder), text: $text)
          .font(.body)
          .textInputAutocapitalization(.never)
          .autocorrectionDisabled()
          .focused($focused)
          .padding(.horizontal, 14)
          .padding(.vertical, 12)
          .background(AppDesign.surface2, in: RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous))
          .overlay(
            RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous)
              .strokeBorder(AppDesign.separator.opacity(0.6), lineWidth: 0.5)
          )
          .accessibilityIdentifier("vocabularyPhrase")
          .onChange(of: text) { _ in errorMessage = nil }
          .onSubmit { submit() }

        if let errorMessage {
          HStack(spacing: 6) {
            KubaiIconView(.alert, size: 14, strokeWidth: 1.9, color: AppDesign.danger)
            Text(LocalizedStringKey(errorMessage))
              .font(.footnote)
              .foregroundStyle(AppDesign.danger)
          }
          .accessibilityIdentifier("vocabularySaveError")
        } else if !text.isEmpty, let validationError {
          Text(LocalizedStringKey(validationError))
            .font(.footnote)
            .foregroundStyle(AppDesign.ink2)
        }

        HStack(spacing: 10) {
          Spacer(minLength: 0)
          Button {
            onDismiss(prompt.id)
          } label: {
            Text(LocalizedStringKey(prompt.cancelTitle))
              .font(.subheadline.weight(.medium))
              .foregroundStyle(.primary)
              .padding(.horizontal, 18)
              .frame(minHeight: 40)
              .background(AppDesign.surface2, in: RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous))
          }
          .buttonStyle(PressFeedbackStyle())
          .disabled(saving)
          .accessibilityIdentifier("cancelVocabulary")

          Button {
            submit()
          } label: {
            HStack(spacing: 6) {
              if saving { ProgressView().controlSize(.small).tint(.white) }
              Text(LocalizedStringKey(prompt.confirmTitle))
                .font(.subheadline.weight(.semibold))
            }
            .foregroundStyle(.white)
            .padding(.horizontal, 18)
            .frame(minHeight: 40)
            .background(
              canSubmit ? AppDesign.accent : Color(uiColor: .systemGray3),
              in: RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous)
            )
          }
          .buttonStyle(PressFeedbackStyle())
          .disabled(!canSubmit)
          .accessibilityIdentifier("saveVocabulary")
        }
      }
      .padding(16)
      .frame(maxWidth: 380)
      .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: AppDesign.Radius.sheet, style: .continuous))
      .overlay(
        RoundedRectangle(cornerRadius: AppDesign.Radius.sheet, style: .continuous)
          .strokeBorder(AppDesign.outline, lineWidth: 0.5)
      )
      .shadow(color: Color.black.opacity(0.20), radius: 28, x: 0, y: 12)
      .padding(.horizontal, 24)
      .transition(reduceMotion ? .opacity : .scale(scale: 0.94).combined(with: .opacity))
    }
    .onAppear {
      text = prompt.initialText
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.08) { focused = true }
    }
  }

  private func submit() {
    guard canSubmit else { return }
    saving = true
    errorMessage = nil
    let submittedPromptID = prompt.id
    let currentText = text
    Task { @MainActor in
      let failure = await prompt.onSubmit(currentText)
      guard prompt.id == submittedPromptID else { return }
      if let failure {
        errorMessage = failure
        saving = false
      } else {
        saving = false
        onDismiss(submittedPromptID)
      }
    }
  }
}

// MARK: - Peel-Style Departure Transition Helper

extension AnyTransition {
  /// Magnet-sticker peel departure for deleted cards; falls back cleanly to fade+scale.
  static func peelDeparture(reduceMotion: Bool) -> AnyTransition {
    if reduceMotion { return .opacity }
    return .asymmetric(
      insertion: .opacity.combined(with: .scale(scale: 0.96)),
      removal: .modifier(
        active: PeelRemovalModifier(progress: 1),
        identity: PeelRemovalModifier(progress: 0)
      )
    )
  }
}

private struct PeelRemovalModifier: ViewModifier {
  let progress: CGFloat
  func body(content: Content) -> some View {
    content
      .scaleEffect(1.0 - 0.04 * progress)
      .opacity(Double(max(0, 1 - progress)))
  }
}

// MARK: - Top-Center Confirmation Toast (40pt height, 16pt corner, 3s)

struct TopConfirmationToastView: View {
  let state: DialogAPI.TopToastState

  var body: some View {
    HStack(spacing: 8) {
      ZStack {
        RoundedRectangle(cornerRadius: AppDesign.Radius.icon, style: .continuous)
          .fill((state.isError ? AppDesign.danger : AppDesign.success).opacity(0.14))
        KubaiIconView(
          state.isError ? .alert : .check,
          size: 13,
          strokeWidth: 2.3,
          color: state.isError ? AppDesign.danger : AppDesign.success
        )
      }
      .frame(width: 24, height: 24)

      Text(LocalizedStringKey(state.message))
        .font(.subheadline.weight(.medium))
        .foregroundStyle(.primary)
        .lineLimit(1)
        .truncationMode(.tail)
    }
    .padding(.leading, 8)
    .padding(.trailing, 14)
    .frame(height: 40)
    .liquidGlass(in: RoundedRectangle(cornerRadius: 16, style: .continuous))
    .shadow(color: Color.black.opacity(0.08), radius: 10, x: 0, y: 4)
    .accessibilityIdentifier("topConfirmationToast")
  }
}

// MARK: - Top-Right Floating Progress Notification (Long / Countable Background Jobs)

struct FloatingProgressNotificationCard: View {
  let state: DialogAPI.ProgressNotificationState
  let onDismiss: () -> Void
  @State private var dragY: CGFloat = 0

  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      HStack(spacing: 12) {
        ZStack {
          RoundedRectangle(cornerRadius: AppDesign.Radius.tile, style: .continuous)
            .fill(state.completed ? AppDesign.success : (state.failed ? AppDesign.danger.opacity(0.14) : AppDesign.accentSoft))
          if state.completed {
            KubaiIconView(.check, size: 17, strokeWidth: 2.5, color: .white)
          } else if state.failed {
            KubaiIconView(.alert, size: 17, strokeWidth: 2.1, color: AppDesign.danger)
          } else {
            KubaiDuotoneIconView(state.icon, size: 18, color: AppDesign.accent)
          }
        }
        .frame(width: 32, height: 32)

        VStack(alignment: .leading, spacing: 2) {
          Text(LocalizedStringKey(state.title))
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(.primary)
            .lineLimit(1)
          Text(LocalizedStringKey(state.detail))
            .font(.caption)
            .monospacedDigit()
            .foregroundStyle(AppDesign.ink2)
            .lineLimit(1)
        }
        .frame(maxWidth: .infinity, alignment: .leading)

        Button {
          if state.canCancel, let onCancel = state.onCancel {
            onCancel()
          } else {
            onDismiss()
          }
        } label: {
          KubaiIconView(.xmark, size: 12, strokeWidth: 2.2, color: AppDesign.ink2)
            .frame(width: 28, height: 28)
            .background(AppDesign.surface2.opacity(0.8), in: Circle())
            .frame(width: 44, height: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressFeedbackStyle())
        .padding(.vertical, -8)
        .padding(.trailing, -8)
        .accessibilityLabel(state.canCancel ? "取消" : "关闭")
      }

      if !state.completed && !state.failed {
        GeometryReader { geo in
          ZStack(alignment: .leading) {
            Capsule()
              .fill(AppDesign.accent.opacity(0.12))
            Capsule()
              .fill(AppDesign.accent)
              .frame(width: max(18, geo.size.width * CGFloat(min(max(state.progress ?? 0.32, 0.08), 1.0))))
          }
        }
        .frame(height: 4)
      }
    }
    .padding(.leading, 14)
    .padding(.trailing, 16)
    .padding(.vertical, 14)
    .frame(maxWidth: 344)
    .liquidGlass(in: RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous))
    .shadow(color: Color.black.opacity(0.12), radius: 14, x: 0, y: 6)
    .contentShape(RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous))
    .offset(y: min(0, dragY))
    .onTapGesture {
      if state.completed, let onTap = state.onTap {
        onTap()
        onDismiss()
      }
    }
    .gesture(
      DragGesture(minimumDistance: 8)
        .onChanged { dragY = $0.translation.height }
        .onEnded { value in
          if value.translation.height < -24 || value.predictedEndTranslation.height < -60, !state.canCancel {
            onDismiss()
          }
          withAnimation(.interactiveSpring(response: 0.3, dampingFraction: 0.86)) { dragY = 0 }
        }
    )
    .accessibilityIdentifier("floatingProgressNotification")
  }
}

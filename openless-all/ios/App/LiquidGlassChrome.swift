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

struct LiquidGlassCircleButton: View {
  let icon: KubaiIconName
  var size: CGFloat = 38
  var iconSize: CGFloat = 18
  var strokeWidth: CGFloat = 1.9
  var tint: Color = .primary
  var secondaryTint: Color? = nil
  var primaryFill: Bool = false
  var disabled: Bool = false
  var label: String
  var identifier: String? = nil
  let action: () -> Void

  @State private var anchorRect: CGRect = .zero
  var onTapWithAnchor: ((CGRect) -> Void)? = nil

  init(
    icon: KubaiIconName,
    size: CGFloat = 38,
    iconSize: CGFloat = 18,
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
    size: CGFloat = 38,
    iconSize: CGFloat = 18,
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
      if let onTapWithAnchor {
        onTapWithAnchor(anchorRect)
      } else {
        action()
      }
    } label: {
      Group {
        if primaryFill {
          KubaiIconView(icon, size: iconSize, strokeWidth: strokeWidth, color: .white)
            .frame(width: size, height: size)
            .background(AppDesign.accent, in: Circle())
            .shadow(color: AppDesign.accent.opacity(0.28), radius: 8, x: 0, y: 3)
        } else {
          KubaiIconView(icon, size: iconSize, strokeWidth: strokeWidth, color: tint, secondaryColor: secondaryTint)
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
    .background(
      GeometryReader { proxy in
        Color.clear
          .onAppear { anchorRect = proxy.frame(in: .global) }
          .onChange(of: proxy.frame(in: .global)) { rect in anchorRect = rect }
      }
    )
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
      size: 38,
      iconSize: 18,
      strokeWidth: 2.1,
      tint: .primary,
      label: "返回",
      identifier: "navBackButton"
    ) {
      if let action { action() } else { dismiss() }
    }
  }
}

struct LiquidGlassNavCapsule<Content: View>: View {
  @ViewBuilder var content: Content
  var body: some View {
    HStack(spacing: 2) {
      content
    }
    .padding(.horizontal, 6)
    .frame(height: 38)
    .liquidGlass(in: Capsule(), interactive: true)
  }
}

// MARK: - Subpage Top Navigation Bar (Consistent Liquid Glass Header)

struct LiquidGlassSubpageNavBar<Trailing: View>: View {
  let title: String
  var onBack: (() -> Void)? = nil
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
    self.trailing = EmptyView()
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

// MARK: - Floating Liquid Glass Bottom Controls (Search Ball & Symmetric Left +)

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
  var onLeadingTap: (() -> Void)? = nil
  var hapticsEnabled: Bool = true

  @State private var focused = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    HStack(spacing: 12) {
      if let leadingButtonIcon, let onLeadingTap, !isOpen {
        Button {
          InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
          onLeadingTap()
        } label: {
          KubaiIconView(leadingButtonIcon, size: 20, strokeWidth: 2.1, color: .primary)
            .frame(width: 52, height: 52)
            .liquidGlass(in: Circle(), interactive: true)
        }
        .buttonStyle(PressFeedbackStyle(scale: 0.92))
        .disabled(leadingButtonDisabled)
        .opacity(leadingButtonDisabled ? 0.45 : 1)
        .accessibilityLabel(LocalizedStringKey(leadingButtonLabel))
        .accessibilityIdentifier(leadingButtonIdentifier)
        .transition(.scale(scale: 0.85).combined(with: .opacity))
      }

      if !isOpen {
        Spacer(minLength: 0)
        Button {
          openSearch()
        } label: {
          KubaiIconView(.search, size: 20, strokeWidth: 1.9, color: .primary)
            .frame(width: 52, height: 52)
            .liquidGlass(in: Circle(), interactive: true)
        }
        .buttonStyle(PressFeedbackStyle(scale: 0.92))
        .accessibilityLabel(LocalizedStringKey(placeholder))
        .accessibilityIdentifier(buttonIdentifier)
        .transition(.scale(scale: 0.88).combined(with: .opacity))
      } else {
        HStack(spacing: 6) {
          NativeSearchField(
            text: $text,
            placeholder: placeholder,
            identifier: searchIdentifier,
            focused: focused
          )
          .frame(height: 44)
          Button {
            closeSearch()
          } label: {
            KubaiIconView(.xmark, size: 14, strokeWidth: 2.2, color: AppDesign.ink2)
              .frame(width: 32, height: 32)
              .background(AppDesign.surface2.opacity(0.75), in: Circle())
              .frame(width: 40, height: 44)
              .contentShape(Rectangle())
          }
          .buttonStyle(PressFeedbackStyle(scale: 0.9))
          .accessibilityLabel("关闭搜索")
          .accessibilityIdentifier(buttonIdentifier + "Close")
        }
        .padding(.leading, 8)
        .padding(.trailing, 6)
        .frame(height: 52)
        .liquidGlass(in: Capsule(), interactive: true)
        .transition(.move(edge: .trailing).combined(with: .opacity))
      }
    }
    .padding(.horizontal, 24)
    .padding(.vertical, 10)
    .animation(ProductMotion.resolve(ProductMotion.spring, reduce: reduceMotion), value: isOpen)
  }

  private func openSearch() {
    InterfaceFeedback.expansionChanged(enabled: hapticsEnabled)
    withAnimation(ProductMotion.resolve(ProductMotion.spring, reduce: reduceMotion)) {
      isOpen = true
      focused = true
    }
  }

  private func closeSearch() {
    InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
    withAnimation(ProductMotion.resolve(ProductMotion.exit, reduce: reduceMotion)) {
      focused = false
      text = ""
      isOpen = false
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
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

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
                .background(
                  RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous)
                    .fill(item.selected || highlightedIndex == index ? AppDesign.surface2.opacity(0.55) : Color.clear)
                )
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
              .disabled(item.disabled || dismissed)
              .opacity(item.disabled ? 0.42 : (appeared ? 1 : 0))
              .offset(y: appeared || reduceMotion ? 0 : -4)
              .animation(
                reduceMotion
                  ? ProductMotion.reduced
                  : ProductMotion.enter.delay(Double(index) * 0.024),
                value: appeared
              )
            }
          }
          .padding(6)
        }
        .frame(width: min(menu.width, max(180, screen.size.width - 32)))
        .frame(maxHeight: maxMenuHeight)
        .fixedSize(horizontal: false, vertical: true)
        .liquidGlass(in: RoundedRectangle(cornerRadius: AppDesign.Radius.panel + 4, style: .continuous))
        .scaleEffect(appeared || reduceMotion ? 1.0 : 0.72, anchor: anchorPoint)
        .opacity(appeared ? 1 : 0)
        .position(position)
      }
      .allowsHitTesting(!dismissed)
      .accessibilityHidden(dismissed)
    }
    .onAppear {
      withAnimation(ProductMotion.resolve(ProductMotion.cornerMorph, reduce: reduceMotion)) {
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
    DispatchQueue.main.asyncAfter(deadline: .now() + (reduceMotion ? 0.12 : 0.18)) {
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
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

  var body: some View {
    GeometryReader { geo in
      let localFrame = CGRect(
        x: state.sourceRect.minX - geo.frame(in: .global).minX,
        y: state.sourceRect.minY - geo.frame(in: .global).minY,
        width: state.sourceRect.width,
        height: state.sourceRect.height
      )
      let maxMenuHeight = max(140, geo.size.height - AppDesign.dockClearance - 120)
      let menuHeight = min(maxMenuHeight, CGFloat(state.items.count) * 46 + 20)
      let showAbove = localFrame.maxY + 12 + menuHeight > geo.size.height - AppDesign.dockClearance - 24
      let cardTargetY = showAbove
        ? max(80 + localFrame.height / 2, localFrame.midY - 24)
        : localFrame.midY
      let menuY = showAbove
        ? max(80 + menuHeight / 2, cardTargetY - localFrame.height / 2 - 12 - menuHeight / 2)
        : min(geo.size.height - AppDesign.dockClearance - 24 - menuHeight / 2, cardTargetY + localFrame.height / 2 + 12 + menuHeight / 2)
      let menuWidth: CGFloat = min(244, max(196, geo.size.width - 32))
      let menuX = min(max(localFrame.maxX - menuWidth / 2, 16 + menuWidth / 2), geo.size.width - 16 - menuWidth / 2)

      ZStack(alignment: .topLeading) {
        // Mid-layer scrim (dock sits above this overlay in RootView)
        Group {
          if reduceTransparency {
            Rectangle().fill(AppDesign.canvas.opacity(0.92))
          } else {
            Rectangle().fill(.ultraThinMaterial)
          }
        }
        .opacity(lifted && !dismissing ? 0.92 : 0)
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

        // Floating Liquid Glass action menu
        ScrollView(.vertical, showsIndicators: false) {
          VStack(spacing: 2) {
            ForEach(Array(state.items.enumerated()), id: \.element.id) { _, item in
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
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
              .disabled(item.disabled || dismissing || actionTriggered)
              .opacity(item.disabled ? 0.42 : 1)
            }
          }
          .padding(6)
        }
        .frame(width: menuWidth)
        .frame(maxHeight: maxMenuHeight)
        .fixedSize(horizontal: false, vertical: true)
        .liquidGlass(in: RoundedRectangle(cornerRadius: AppDesign.Radius.panel + 4, style: .continuous))
        .scaleEffect(lifted && !dismissing ? 1.0 : 0.84, anchor: showAbove ? .bottomTrailing : .topTrailing)
        .opacity(lifted && !dismissing ? 1 : 0)
        .position(x: menuX, y: menuY)
      }
      .allowsHitTesting(!dismissing && !actionTriggered)
      .accessibilityHidden(dismissing)
      .animation(ProductMotion.resolve(ProductMotion.settle, reduce: reduceMotion), value: lifted)
      .animation(ProductMotion.resolve(ProductMotion.exit, reduce: reduceMotion), value: dismissing)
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

// MARK: - Liquid Glass Undo Toast Bar

struct LiquidGlassUndoBar: View {
  let state: DialogAPI.UndoToastState
  let onUndo: () -> Void

  var body: some View {
    HStack(spacing: 12) {
      Text(LocalizedStringKey(state.message))
        .font(.subheadline.weight(.medium))
        .foregroundStyle(.primary)
        .lineLimit(2)
      Spacer(minLength: 4)
      if !state.actionTitle.isEmpty {
        Button {
          InterfaceFeedback.selectionChanged(enabled: true)
          onUndo()
        } label: {
          HStack(spacing: 4) {
            KubaiIconView(.undo, size: 14, strokeWidth: 2.1, color: AppDesign.accent)
            Text(LocalizedStringKey(state.actionTitle))
              .font(.subheadline.weight(.semibold))
              .foregroundStyle(AppDesign.accent)
          }
          .padding(.horizontal, 12)
          .frame(minHeight: 34)
          .background(AppDesign.accentSoft, in: Capsule())
        }
        .buttonStyle(PressFeedbackStyle())
        .accessibilityIdentifier("undoToastAction")
      }
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 10)
    .frame(minHeight: 48)
    .liquidGlass(in: Capsule(), interactive: true)
    .padding(.horizontal, 20)
    .accessibilityIdentifier("undoToastBar")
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
              validationError != nil || saving ? Color(uiColor: .systemGray3) : AppDesign.accent,
              in: RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous)
            )
          }
          .buttonStyle(PressFeedbackStyle())
          .disabled(validationError != nil || saving)
          .accessibilityIdentifier("saveVocabulary")
        }
      }
      .padding(22)
      .frame(maxWidth: 380)
      .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous))
      .overlay(
        RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous)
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
    guard !saving, validationError == nil else { return }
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
      .scaleEffect(1.0 - 0.06 * progress, anchor: .topLeading)
      .rotationEffect(.degrees(Double(progress) * -3.5), anchor: .topLeading)
      .rotation3DEffect(.degrees(Double(progress) * 16), axis: (x: 1, y: -0.6, z: 0), perspective: 0.6)
      .offset(x: progress * 14, y: -progress * 18)
      .opacity(Double(max(0, 1 - progress * 1.15)))
  }
}

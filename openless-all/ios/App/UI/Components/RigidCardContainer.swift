import SwiftUI
import UIKit

/// Zero-overhead global frame lookup box: captures a weak `UIView` reference once on mount
/// without triggering SwiftUI `PreferenceKey` or `@State` churn during 120Hz scrolling.
@MainActor
final class GlobalFrameRegistry {
  private final class WeakView {
    weak var view: UIView?
    init(_ view: UIView) { self.view = view }
  }

  private var views: [String: WeakView] = [:]

  func register(id: String, view: UIView) {
    if views[id]?.view !== view { views[id] = WeakView(view) }
  }

  func unregister(id: String, view: UIView) {
    if views[id]?.view === view { views.removeValue(forKey: id) }
  }

  func frame(for id: String) -> CGRect? {
    guard let view = views[id]?.view, view.window != nil else { return nil }
    let rect = view.convert(view.bounds, to: nil)
    guard rect.width > 1, rect.height > 1 else { return nil }
    return rect
  }
}

private struct GlobalFrameProbeView: UIViewRepresentable {
  let id: String
  let registry: GlobalFrameRegistry

  final class Probe: UIView {
    weak var registry: GlobalFrameRegistry?
    var id = ""
  }

  func makeUIView(context: Context) -> Probe {
    let view = Probe(frame: .zero)
    view.isUserInteractionEnabled = false
    view.backgroundColor = .clear
    return view
  }

  func updateUIView(_ uiView: Probe, context: Context) {
    if uiView.registry !== registry || uiView.id != id {
      uiView.registry?.unregister(id: uiView.id, view: uiView)
      uiView.registry = registry
      uiView.id = id
    }
    registry.register(id: id, view: uiView)
  }

  static func dismantleUIView(_ uiView: Probe, coordinator: ()) {
    uiView.registry?.unregister(id: uiView.id, view: uiView)
  }
}

extension View {
  func registerGlobalFrame(id: String, in registry: GlobalFrameRegistry) -> some View {
    background(GlobalFrameProbeView(id: id, registry: registry).allowsHitTesting(false))
  }
}

// MARK: - L3 Rigid Card Container & Peel-Up / Zoom Motion Primitives

/// Wraps a card surface and all inner text/icons in a single composite layer (`compositingGroup()`)
/// so translation, scale, reorder, peel-up departure, and spring shifts move the entire card
/// as one indivisible rigid body — eliminating text detachment, layout twitching, and layer tearing.
struct RigidCardContainer<Content: View>: View {
  let cornerRadius: CGFloat
  let fillColor: Color
  let strokeColor: Color
  let strokeWidth: CGFloat
  let shadowEnabled: Bool
  @ViewBuilder let content: () -> Content

  @Environment(\.colorScheme) private var colorScheme

  init(
    cornerRadius: CGFloat = AppDesign.Radius.card,
    fillColor: Color = AppDesign.surface,
    strokeColor: Color = AppDesign.cardBorder,
    strokeWidth: CGFloat = 0.5,
    shadowEnabled: Bool = false,
    @ViewBuilder content: @escaping () -> Content
  ) {
    self.cornerRadius = cornerRadius
    self.fillColor = fillColor
    self.strokeColor = strokeColor
    self.strokeWidth = strokeWidth
    self.shadowEnabled = shadowEnabled
    self.content = content
  }

  var body: some View {
    let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
    content()
      .background(fillColor, in: shape)
      .overlay(
        shape.strokeBorder(strokeColor, lineWidth: strokeWidth)
      )
      .clipShape(shape)
      .contentShape(shape)
      .shadow(
        color: shadowEnabled && colorScheme == .light ? Color.black.opacity(0.04) : .clear,
        radius: shadowEnabled && colorScheme == .light ? 8 : 0,
        x: 0,
        y: shadowEnabled && colorScheme == .light ? 2 : 0
      )
  }
}

/// Smooth Peel-Up Deletion Modifier (`0 -> 180ms` elevated `zIndex`, upward peel & dissolve).
/// Keeps ONE stable structural view identity (no conditional `.compositingGroup()` branch) so
/// toggling `isDeparting` never destroys/recreates the card subtree or stutters during collapse.
struct PeelUpDepartureModifier: ViewModifier {
  let isDeparting: Bool
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  func body(content: Content) -> some View {
    if reduceMotion {
      content
        .opacity(isDeparting ? 0 : 1)
        .zIndex(isDeparting ? 80 : 0)
        .allowsHitTesting(!isDeparting)
    } else {
      content
        .scaleEffect(isDeparting ? 0.96 : 1.0, anchor: .top)
        .rotation3DEffect(
          .degrees(isDeparting ? -12 : 0),
          axis: (x: 1, y: 0, z: 0),
          anchor: .top,
          perspective: 0.45
        )
        .offset(y: isDeparting ? -18 : 0)
        .opacity(isDeparting ? 0 : 1)
        .zIndex(isDeparting ? 80 : 0)
        .allowsHitTesting(!isDeparting)
    }
  }
}

extension View {
  /// Applies L3 peel-up departure choreography to a card before it is removed from the data source.
  func peelUpDeparture(_ isDeparting: Bool) -> some View {
    modifier(PeelUpDepartureModifier(isDeparting: isDeparting))
  }

  /// Marks a card as the iOS 18+ fluid zoom source when pushing into its detail page.
  @ViewBuilder
  func zoomTransitionSource<ID: Hashable>(id: ID, in namespace: Namespace.ID?) -> some View {
    if #available(iOS 18.0, *), let namespace {
      self.matchedTransitionSource(id: id, in: namespace)
    } else {
      self
    }
  }

  /// Marks a detail view as the iOS 18+ fluid zoom destination matching `zoomTransitionSource`.
  @ViewBuilder
  func zoomTransitionDestination<ID: Hashable>(id: ID?, in namespace: Namespace.ID?) -> some View {
    if #available(iOS 18.0, *), let id, let namespace {
      self.navigationTransition(.zoom(sourceID: id, in: namespace))
    } else {
      self
    }
  }
}

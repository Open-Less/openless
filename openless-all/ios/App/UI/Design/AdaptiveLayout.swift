import SwiftUI
import UIKit
import os

let adaptiveLogger = Logger(subsystem: "app.openless.ios", category: "adaptive")

// MARK: - L0 Adaptive Window Geometry (iPhone Duo / iPad / iPhone)

/// The system-preferred edge for a vertical bar. Mirrors `UIVerticalBarEdge` without
/// leaking the iOS 27.1-only type into iOS 16 deployment surfaces.
enum AdaptiveSideRailEdge: Equatable, Sendable {
  case leading
  case trailing
}

enum AdaptiveWidthTier: Equatable, Sendable {
  /// `< 640`: ordinary iPhone, Duo cover, narrow iPad split.
  case compact
  /// `640...799`: narrow inner display / medium split.
  case medium
  /// `>= 800`: unfolded landscape, wide iPad.
  case wide

  init(width: CGFloat) {
    if width >= 800 {
      self = .wide
    } else if width >= 640 {
      self = .medium
    } else {
      self = .compact
    }
  }

  var pageMargin: CGFloat {
    self == .compact ? 16 : 24
  }

  var columnGap: CGFloat {
    switch self {
    case .compact: 0
    case .medium: 16
    case .wide: 24
    }
  }

  var usesTwoColumnGroups: Bool {
    self != .compact
  }
}

/// Live geometry of the current window in its own coordinate space. `RootShellView`
/// publishes this into the environment; children never inspect `UIScreen.main` or the
/// first scene's window to decide layout.
struct AdaptiveWindowGeometry: Equatable {
  var windowSize: CGSize = .zero
  var safeAreaInsets: EdgeInsets = EdgeInsets()
  var sideRailEdge: AdaptiveSideRailEdge?
  /// Active occlusion regions (frames in window coordinates, margins included).
  var occlusionRegions: [CGRect] = []
  /// Active division regions (frames in window coordinates, margins included).
  var divisionRegions: [CGRect] = []
  /// Height of a docked software keyboard intersecting the window, if any.
  var keyboardHeight: CGFloat = 0
  /// True once the current scene has reported a physical hinge (iPhone Duo).
  var isFoldableDevice: Bool = false

  static let `default` = AdaptiveWindowGeometry()

  // MARK: Usable area

  /// Window bounds in the observer's coordinate space.
  var fullRect: CGRect {
    CGRect(origin: .zero, size: windowSize)
  }

  /// Window minus safe areas and active occlusions. The safe area is applied once.
  var usableRect: CGRect {
    guard windowSize.width > 0, windowSize.height > 0 else { return .zero }
    var rect = fullRect.inset(by: UIEdgeInsets(
      top: safeAreaInsets.top,
      left: safeAreaInsets.leading,
      bottom: safeAreaInsets.bottom,
      right: safeAreaInsets.trailing
    ))
    for occlusion in occlusionRegions where occlusion.width > 0 && occlusion.height > 0 {
      rect = Self.largestRect(in: Self.subtracting(occlusion, from: rect))
    }
    return rect
  }

  var usableWidth: CGFloat { max(0, usableRect.width) }
  var usableHeight: CGFloat { max(0, usableRect.height) }

  // MARK: Division / reserved regions

  /// Active vertical divisions (seam is taller than wide). Returns the usable panes
  /// to the left/right of the division frame, already excluding the reserved region.
  var verticalPanes: (left: CGRect, right: CGRect)? {
    guard let division = divisionRegions.first(where: { $0.height > $0.width && $0.intersects(usableRect) }) else {
      return nil
    }
    let base = usableRect
    let left = CGRect(
      x: base.minX,
      y: base.minY,
      width: max(0, min(base.maxX, division.minX) - base.minX),
      height: base.height
    )
    let right = CGRect(
      x: max(base.minX, min(base.maxX, division.maxX)),
      y: base.minY,
      width: max(0, base.maxX - max(base.minX, min(base.maxX, division.maxX))),
      height: base.height
    )
    guard left.width > 0, right.width > 0 else { return nil }
    return (left, right)
  }

  /// Active horizontal divisions (seam is wider than tall).
  var horizontalPanes: (top: CGRect, bottom: CGRect)? {
    guard let division = divisionRegions.first(where: { $0.width > $0.height && $0.intersects(usableRect) }) else {
      return nil
    }
    let base = usableRect
    let top = CGRect(
      x: base.minX,
      y: base.minY,
      width: base.width,
      height: max(0, min(base.maxY, division.minY) - base.minY)
    )
    let bottom = CGRect(
      x: base.minX,
      y: max(base.minY, min(base.maxY, division.maxY)),
      width: base.width,
      height: max(0, base.maxY - max(base.minY, min(base.maxY, division.maxY)))
    )
    guard top.height > 0, bottom.height > 0 else { return nil }
    return (top, bottom)
  }

  var hasVerticalDivision: Bool { verticalPanes != nil }
  var hasHorizontalDivision: Bool { horizontalPanes != nil }

  /// Continuous regions available for content (division-aware, occlusions removed).
  var continuousRegions: [CGRect] {
    if let panes = verticalPanes {
      return [panes.left, panes.right]
    }
    if let panes = horizontalPanes {
      return [panes.top, panes.bottom]
    }
    return [usableRect]
  }

  /// Largest uninterrupted region. Used for single-page fallbacks and overlays.
  var largestContinuousRect: CGRect {
    continuousRegions.max(by: { $0.width * $0.height < $1.width * $1.height }) ?? usableRect
  }

  /// The width used to choose page margins / column counts. With an active vertical
  /// division each side is solved independently; otherwise the continuous window width is used.
  var effectiveWidth: CGFloat {
    if let panes = verticalPanes {
      return max(panes.left.width, panes.right.width)
    }
    return usableWidth
  }

  var tier: AdaptiveWidthTier {
    AdaptiveWidthTier(width: effectiveWidth)
  }

  var pageMargin: CGFloat { tier.pageMargin }
  var columnGap: CGFloat { tier.columnGap }

  /// Body content width: `C = min(W - 2 * margin, 1080)`.
  var contentWidth: CGFloat {
    min(max(0, effectiveWidth - 2 * pageMargin), 1080)
  }

  var usesSideRail: Bool { sideRailEdge != nil }
  /// Duo uses the native TabView tab bar in every posture (vertical rail or bottom bar);
  /// ordinary iPhone / iPad keep the custom Liquid Glass bottom dock.
  var usesNativeTabBar: Bool { isFoldableDevice || usesSideRail }
  var usesCompactHeight: Bool { largestContinuousRect.height < 500 }

  /// Bottom clearance injected into root scroll views. Rail windows have no bottom dock,
  /// so only a small breathing room remains; bottom-bar windows reserve `6 + 62 + 12 = 80`.
  var rootScrollBottomClearance: CGFloat {
    usesSideRail ? 16 : 80
  }

  /// Whether Settings/root screens use the shared inline title + search row instead of
  /// the ordinary iPhone large-title toolbar + overlay search.
  var prefersInlineTitleHeader: Bool {
    usesSideRail || AdaptiveWidthTier(width: usableWidth) != .compact || UIDevice.current.userInterfaceIdiom == .pad
  }

  /// Bottom horizontal dock metrics (DOCK-01). The group is centered with at least the
  /// page margin on both sides; `left` is also the trailing inset of the `+` button.
  func bottomDockMetrics(buttonSize: CGFloat? = nil) -> (tabWidth: CGFloat, buttonSize: CGFloat, left: CGFloat) {
    let width = usableWidth
    let margin = AdaptiveWidthTier(width: width).pageMargin
    let button = buttonSize ?? (width < 252 ? 44 : 60)
    let gap: CGFloat = 8
    let tabWidth = max(0, min(328, width - 2 * margin - button - gap))
    let groupWidth = tabWidth + gap + button
    let left = max(margin, (width - groupWidth) / 2)
    return (tabWidth, button, left)
  }

  /// Settings two-column groups: either width tier ≥ 640, or both sides of a vertical
  /// division can hold a group (min 288 each).
  var usesTwoColumnGroups: Bool {
    if let panes = verticalPanes {
      return panes.left.width >= 288 && panes.right.width >= 288
    }
    return tier.usesTwoColumnGroups
  }

  /// Settings catalog/detail side-by-side eligibility.
  /// Returns the catalog and detail rects when the current window can host both.
  func settingsSplitRects(detailMinimumWidth: CGFloat = 408) -> (catalog: CGRect, detail: CGRect)? {
    if let panes = verticalPanes {
      guard panes.left.width >= 300, panes.right.width >= detailMinimumWidth else { return nil }
      return (panes.left, panes.right)
    }
    guard tier == .wide else { return nil }
    let base = usableRect
    let content = min(base.width - 2 * pageMargin, 1080)
    guard content > 0 else { return nil }
    let catalogWidth = min(max(300, 0.36 * content), 360)
    let detailWidth = content - catalogWidth - columnGap
    guard detailWidth >= detailMinimumWidth else { return nil }
    let contentMinX = base.minX + (base.width - content) / 2
    let catalog = CGRect(x: contentMinX, y: base.minY, width: catalogWidth, height: base.height)
    let detail = CGRect(
      x: contentMinX + catalogWidth + columnGap,
      y: base.minY,
      width: detailWidth,
      height: base.height
    )
    return (catalog, detail)
  }

  // MARK: Rect helpers

  private static func subtracting(_ hole: CGRect, from rect: CGRect) -> [CGRect] {
    let intersection = hole.intersection(rect)
    guard !intersection.isNull, !intersection.isEmpty else { return [rect] }
    var result: [CGRect] = []
    if intersection.minY > rect.minY {
      result.append(CGRect(x: rect.minX, y: rect.minY, width: rect.width, height: intersection.minY - rect.minY))
    }
    if intersection.maxY < rect.maxY {
      result.append(CGRect(x: rect.minX, y: intersection.maxY, width: rect.width, height: rect.maxY - intersection.maxY))
    }
    if intersection.minX > rect.minX {
      result.append(CGRect(x: rect.minX, y: intersection.minY, width: intersection.minX - rect.minX, height: intersection.height))
    }
    if intersection.maxX < rect.maxX {
      result.append(CGRect(x: intersection.maxX, y: intersection.minY, width: rect.maxX - intersection.maxX, height: intersection.height))
    }
    return result.filter { $0.width > 0.5 && $0.height > 0.5 }
  }

  private static func largestRect(in rects: [CGRect]) -> CGRect {
    rects.max(by: { $0.width * $0.height < $1.width * $1.height }) ?? .zero
  }
}

@MainActor
final class AdaptiveWindowModel: ObservableObject {
  @Published private(set) var geometry = AdaptiveWindowGeometry.default
  private var safeAreaInsets = EdgeInsets()
  private var sideRailEdge: AdaptiveSideRailEdge?
  private var edgeClearTask: Task<Void, Never>?
  private var isFoldableDevice = false

  func markFoldableDevice() {
    guard !isFoldableDevice else { return }
    isFoldableDevice = true
    adaptiveLogger.notice("hinge reported: Duo native tab bar path enabled")
    publishGeometry()
  }

  func updateTraits(edge: AdaptiveSideRailEdge?, safeAreaInsets insets: UIEdgeInsets) {
    let edgeInsets = EdgeInsets(top: insets.top, leading: insets.left, bottom: insets.bottom, trailing: insets.right)
    let insetsChanged = edgeInsets != safeAreaInsets
    if insetsChanged {
      safeAreaInsets = edgeInsets
      adaptiveLogger.notice("windowSafeArea changed t=\(Int(edgeInsets.top)) l=\(Int(edgeInsets.leading)) b=\(Int(edgeInsets.bottom)) r=\(Int(edgeInsets.trailing))")
    }
    if let edge {
      edgeClearTask?.cancel()
      edgeClearTask = nil
      if edge != sideRailEdge {
        sideRailEdge = edge
        adaptiveLogger.notice("verticalBarEdge changed to \(String(describing: edge), privacy: .public)")
      }
      publishGeometry()
    } else if sideRailEdge != nil {
      // During fold/rotation transitions the trait briefly reports `unspecified`.
      // Keep the side rail until the new posture settles so the system tab bar does
      // not tear down and rebuild mid-animation.
      if edgeClearTask == nil {
        edgeClearTask = Task { [weak self] in
          try? await Task.sleep(for: .milliseconds(420))
          guard !Task.isCancelled, let self else { return }
          self.sideRailEdge = nil
          self.edgeClearTask = nil
          adaptiveLogger.notice("verticalBarEdge changed to nil")
          self.publishGeometry()
        }
      }
      if insetsChanged { publishGeometry() }
    } else {
      publishGeometry()
    }
  }

  private func publishGeometry() {
    var next = geometry
    next.sideRailEdge = sideRailEdge
    next.safeAreaInsets = safeAreaInsets
    next.isFoldableDevice = isFoldableDevice
    if next != geometry {
      geometry = next
    }
  }

  func updateSnapshot(_ snapshot: AdaptiveGeometrySnapshot) {
    if snapshot.safeAreaInsets != safeAreaInsets {
      safeAreaInsets = snapshot.safeAreaInsets
    }
    var next = geometry
    next.windowSize = snapshot.size
    next.safeAreaInsets = safeAreaInsets
    next.sideRailEdge = sideRailEdge
    next.occlusionRegions = snapshot.occlusionRegions
    next.divisionRegions = snapshot.divisionRegions
    next.isFoldableDevice = isFoldableDevice
    if next != geometry {
      geometry = next
      let insets = safeAreaInsets
      let edge = sideRailEdge
      let occ = snapshot.occlusionRegions.map { "\(Int($0.origin.x)),\(Int($0.origin.y)) \(Int($0.width))x\(Int($0.height))" }.joined(separator: "; ")
      let div = snapshot.divisionRegions.map { "\(Int($0.origin.x)),\(Int($0.origin.y)) \(Int($0.width))x\(Int($0.height))" }.joined(separator: "; ")
      adaptiveLogger.notice("geometry size=\(Int(snapshot.size.width))x\(Int(snapshot.size.height)) safe=(t:\(Int(insets.top)),l:\(Int(insets.leading)),b:\(Int(insets.bottom)),r:\(Int(insets.trailing))) occ=\(occ, privacy: .public) div=\(div, privacy: .public) edge=\(String(describing: edge), privacy: .public)")
    }
  }
}

private struct AdaptiveWindowGeometryKey: EnvironmentKey {
  static let defaultValue = AdaptiveWindowGeometry.default
}

extension EnvironmentValues {
  var adaptiveWindow: AdaptiveWindowGeometry {
    get { self[AdaptiveWindowGeometryKey.self] }
    set { self[AdaptiveWindowGeometryKey.self] = newValue }
  }
}

// MARK: - Trait Observation (UIVerticalBarEdge, iOS 27.1+)

/// Reports the current container's system-preferred vertical bar edge. Returns `nil`
/// when the system has no preference (ordinary iPhone / iPad / Duo portrait inner).
struct AdaptiveHostTraits: Equatable {
  var edge: AdaptiveSideRailEdge?
  var safeAreaInsets: UIEdgeInsets
}

struct AdaptiveTraitObserver: UIViewRepresentable {
  var onChange: (AdaptiveHostTraits) -> Void
  var onFoldable: (() -> Void)? = nil

  func makeUIView(context: Context) -> ObservingView {
    let view = ObservingView()
    view.onChange = onChange
    view.onFoldable = onFoldable
    return view
  }

  func updateUIView(_ uiView: ObservingView, context: Context) {
    uiView.onChange = onChange
    uiView.onFoldable = onFoldable
    uiView.report()
  }

  final class ObservingView: UIView {
    var onChange: ((AdaptiveHostTraits) -> Void)?
    var onFoldable: (() -> Void)?
    private var lastTraits: AdaptiveHostTraits?
    private var hasReported = false
    private var traitToken: Any?
    private var hingeInteraction: AnyObject?

    override func didMoveToWindow() {
      super.didMoveToWindow()
      installTraitObservationIfNeeded()
      installHingeObservationIfNeeded()
      report()
    }

    override func didMoveToSuperview() {
      super.didMoveToSuperview()
      report()
    }

    override func layoutSubviews() {
      super.layoutSubviews()
      report()
    }

    private func installTraitObservationIfNeeded() {
      guard traitToken == nil else { return }
      if #available(iOS 27.1, *) {
        traitToken = registerForTraitChanges(UITraitCollection.systemTraitsAffectingVerticalBarEdge.flatMap { $0 }) { (view: Self, _: UITraitCollection) in
          view.report()
        }
      }
    }

    private func installHingeObservationIfNeeded() {
      guard hingeInteraction == nil else { return }
      if #available(iOS 27.1, *) {
        let interaction = UIHingeInteraction { [weak self] _, update in
          if update.hinge != nil {
            self?.onFoldable?()
          }
        }
        addInteraction(interaction)
        hingeInteraction = interaction
      }
    }

    func report() {
      // A second integrated screen is a foldable-device capability signal (iPhone Duo).
      if UIScreen.screens.count > 1 {
        onFoldable?()
      }
      let edge: AdaptiveSideRailEdge?
      if #available(iOS 27.1, *) {
        switch traitCollection.verticalBarEdge {
        case .leading: edge = .leading
        case .trailing: edge = .trailing
        default: edge = nil
        }
      } else {
        edge = nil
      }
      let traits = AdaptiveHostTraits(
        edge: edge,
        safeAreaInsets: window?.safeAreaInsets ?? .zero
      )
      guard !hasReported || traits != lastTraits else { return }
      hasReported = true
      lastTraits = traits
      onChange?(traits)
    }
  }
}

// MARK: - Geometry Reporter (GeometryProxy reservedRegions, iOS 27.1+)

struct AdaptiveGeometrySnapshot: Equatable {
  var size: CGSize
  var safeAreaInsets: EdgeInsets
  var occlusionRegions: [CGRect]
  var divisionRegions: [CGRect]
}

extension GeometryProxy {
  /// Reads the current window's reserved regions when the SDK/runtime supports it.
  func adaptiveSnapshot() -> AdaptiveGeometrySnapshot {
    var occlusions: [CGRect] = []
    var divisions: [CGRect] = []
    if #available(iOS 27.1, *) {
      occlusions = reservedRegions(kind: .occlusion).filter(\.isActive).map(\.frame)
      divisions = reservedRegions(kind: .division).filter(\.isActive).map(\.frame)
    }
    return AdaptiveGeometrySnapshot(
      size: size,
      safeAreaInsets: safeAreaInsets,
      occlusionRegions: occlusions,
      divisionRegions: divisions
    )
  }
}


// MARK: - Adaptive Card Columns (Vocabulary / Styles / Market)

/// Reflows a single ordered list into 1–3 columns (min width 288, spacing 16) on wide
/// windows, and keeps a real division seam intact by placing one column in each pane.
struct AdaptiveCardColumns<Item: Identifiable, Content: View>: View {
  @Environment(\.adaptiveWindow) private var geometry
  let items: [Item]
  let minItemWidth: CGFloat
  let itemSpacing: CGFloat
  let maxColumns: Int
  let content: (Int, Item) -> Content

  init(
    items: [Item],
    minItemWidth: CGFloat = 288,
    itemSpacing: CGFloat = 16,
    maxColumns: Int = 3,
    @ViewBuilder content: @escaping (Int, Item) -> Content
  ) {
    self.items = items
    self.minItemWidth = minItemWidth
    self.itemSpacing = itemSpacing
    self.maxColumns = maxColumns
    self.content = content
  }

  var body: some View {
    if let panes = geometry.verticalPanes {
      let margin = geometry.pageMargin
      let seam = max(0, panes.right.minX - panes.left.maxX)
      let leftWidth = max(0, panes.left.width - 2 * margin)
      let rightWidth = max(0, panes.right.width - 2 * margin)
      let leftItems = items.enumerated().filter { $0.offset % 2 == 0 }.map(\.element)
      let rightItems = items.enumerated().filter { $0.offset % 2 == 1 }.map(\.element)
      HStack(alignment: .top, spacing: 0) {
        LazyVStack(spacing: itemSpacing) {
          ForEach(Array(leftItems.enumerated()), id: \.element.id) { idx, item in
            content(idx * 2, item)
          }
        }
        .frame(width: leftWidth, alignment: .top)
        .padding(.horizontal, margin)

        Color.clear.frame(width: seam, height: 1)

        LazyVStack(spacing: itemSpacing) {
          ForEach(Array(rightItems.enumerated()), id: \.element.id) { idx, item in
            content(idx * 2 + 1, item)
          }
        }
        .frame(width: rightWidth, alignment: .top)
        .padding(.horizontal, margin)
      }
      .frame(maxWidth: .infinity, alignment: .leading)
    } else {
      let contentWidth = geometry.contentWidth
      let count = max(1, min(maxColumns, Int((contentWidth + itemSpacing) / (minItemWidth + itemSpacing))))
      LazyVGrid(
        columns: Array(repeating: GridItem(.flexible(), spacing: itemSpacing, alignment: .top), count: count),
        spacing: itemSpacing
      ) {
        ForEach(Array(items.enumerated()), id: \.element.id) { idx, item in
          content(idx, item)
        }
      }
      .frame(maxWidth: contentWidth)
      .frame(maxWidth: .infinity)
    }
  }
}


/// Marks the scene as foldable when the system reports a hinge. `hinge` may be nil
/// transiently; once seen we keep the Duo native-tab-bar path for the scene lifetime.
struct HingePresenceModifier: ViewModifier {
  let onFoldable: () -> Void

  func body(content: Content) -> some View {
    if #available(iOS 27.1, *) {
      content.onHingeChange { _, newContext in
        if newContext.hinge != nil {
          onFoldable()
        }
      }
    } else {
      content
    }
  }
}


// MARK: - Native Tab Bar Frame Observer (Duo portrait inner `+` anchor)

/// Finds the system `UITabBar` created by the native TabView and reports its frame in
/// window coordinates so the independent `+` can sit 8pt to its trailing side.
struct TabBarFrameObserver: UIViewRepresentable {
  var onChange: (CGRect?) -> Void

  func makeUIView(context: Context) -> ObservingView {
    let view = ObservingView()
    view.onChange = onChange
    return view
  }

  func updateUIView(_ uiView: ObservingView, context: Context) {
    uiView.onChange = onChange
    uiView.report()
  }

  final class ObservingView: UIView {
    var onChange: ((CGRect?) -> Void)?
    private var lastFrame: CGRect?
    private var hasReported = false

    override func didMoveToWindow() {
      super.didMoveToWindow()
      report()
    }

    override func layoutSubviews() {
      super.layoutSubviews()
      report()
    }

    func report() {
      guard let window else {
        if !hasReported || lastFrame != nil {
          hasReported = true
          lastFrame = nil
          onChange?(nil)
        }
        return
      }
      var found: UITabBar?
      func search(_ view: UIView) {
        if found != nil { return }
        if let tabBar = view as? UITabBar {
          found = tabBar
          return
        }
        for subview in view.subviews {
          search(subview)
        }
      }
      search(window)
      var frame: CGRect?
      if let tabBar = found, !tabBar.isHidden, tabBar.alpha > 0.01, tabBar.bounds.width > 0, tabBar.bounds.height > 0 {
        // Prefer the floating capsule/platter view inside the system tab bar; its frame
        // is the visible capsule that the independent `+` should sit next to.
        var platter: UIView?
        func searchPlatter(_ view: UIView) {
          for subview in view.subviews {
            let bounds = subview.bounds
            if !subview.isHidden, subview.alpha > 0.01 {
              let horizontal = bounds.width > 120 && bounds.width <= tabBar.bounds.width - 20
                && bounds.height >= 40 && bounds.height <= 100
              let vertical = bounds.height > 100 && bounds.height <= tabBar.bounds.height - 20
                && bounds.width >= 40 && bounds.width <= 100
              if horizontal || vertical {
                if let current = platter {
                  if bounds.width * bounds.height > current.bounds.width * current.bounds.height {
                    platter = subview
                  }
                } else {
                  platter = subview
                }
              }
            }
            searchPlatter(subview)
          }
        }
        searchPlatter(tabBar)
        let target = platter ?? tabBar
        frame = target.convert(target.bounds, to: window)
      }
      guard !hasReported || frame != lastFrame else { return }
      hasReported = true
      lastFrame = frame
      onChange?(frame)
    }
  }
}


/// Constrains non-grid content (empty states, forms) to the left pane when a vertical
/// division is active, so it never crosses the physical seam.
struct AdaptivePaneContainer<Content: View>: View {
  @Environment(\.adaptiveWindow) private var geometry
  @ViewBuilder let content: () -> Content

  var body: some View {
    if let panes = geometry.verticalPanes {
      let margin = geometry.pageMargin
      HStack(alignment: .top, spacing: 0) {
        content()
          .frame(width: max(0, panes.left.width - 2 * margin))
          .padding(.horizontal, margin)
        Color.clear.frame(height: 0)
      }
      .frame(maxWidth: .infinity, alignment: .leading)
    } else {
      content()
        .padding(.horizontal, geometry.pageMargin)
        .frame(maxWidth: geometry.contentWidth)
        .frame(maxWidth: .infinity)
    }
  }
}


/// Keeps bottom floating search bars inside the left pane on a divided window and
/// centers them at a bounded width on wide continuous windows.
struct AdaptiveBottomSearchContainer<Content: View>: View {
  @Environment(\.adaptiveWindow) private var geometry
  @ViewBuilder let content: () -> Content

  var body: some View {
    if let panes = geometry.verticalPanes {
      HStack(spacing: 0) {
        content()
          .frame(width: panes.left.width)
        Color.clear.frame(height: 0)
      }
      .frame(maxWidth: .infinity, alignment: .leading)
    } else {
      content()
        .frame(maxWidth: 600)
        .frame(maxWidth: .infinity)
    }
  }
}

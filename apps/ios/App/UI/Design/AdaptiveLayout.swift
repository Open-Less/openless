import SwiftUI
import UIKit
import os

let adaptiveLogger = Logger(subsystem: "app.openless.ios", category: "adaptive")

// MARK: - L0 Adaptive Window Geometry (iPhone Duo / iPad / iPhone)

/// The system-preferred edge for a vertical bar. Mirrors `UIVerticalBarEdge` / SwiftUI
/// `toolbarVerticalEdge` without leaking iOS 27.1-only types into iOS 16 deployment surfaces.
enum AdaptiveSideRailEdge: Equatable, Sendable {
  case leading
  case trailing
}

enum AdaptiveWidthTier: Equatable, Sendable {
  /// `< 640`: ordinary iPhone, Duo cover, narrow split.
  case compact
  /// `640...799`: Duo portrait inner display / medium split.
  case medium
  /// `>= 800`: unfolded Duo landscape, wide iPad.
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
/// publishes this into the environment; children never inspect `UIScreen.main` or
/// `UIScreen.screens` to decide layout.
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

  static let `default` = AdaptiveWindowGeometry()

  // MARK: Keyboard & Rail State

  var isDockedKeyboardVisible: Bool {
    keyboardHeight > 20
  }

  /// True when the system places navigation/tab chrome vertically along a side edge.
  var usesSideRail: Bool { activeSideRailEdge != nil }

  /// Active side rail edge after accounting for docked keyboard yield.
  var activeSideRailEdge: AdaptiveSideRailEdge? {
    isDockedKeyboardVisible ? nil : sideRailEdge
  }

  /// Measured side-rail band width from window safe area insets.
  var sideRailInsetWidth: CGFloat {
    switch activeSideRailEdge {
    case .leading: max(0, safeAreaInsets.leading)
    case .trailing: max(0, safeAreaInsets.trailing)
    case nil: 0
    }
  }

  // MARK: Usable Area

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

  /// Lowest edge of any active top-band occlusion (e.g. inner camera on Duo).
  var topOcclusionClearance: CGFloat {
    let topMaxY = occlusionRegions
      .filter { $0.width > 0 && $0.height > 0 && $0.minY < 120 }
      .map(\.maxY)
      .max() ?? 0
    return max(safeAreaInsets.top, topMaxY)
  }

  /// Leading / trailing horizontal inset occupied by a top-band occlusion so headers and
  /// toasts avoid the camera single-sided without adding symmetric dead space.
  var topOcclusionHorizontalInsets: (leading: CGFloat, trailing: CGFloat) {
    guard windowSize.width > 0 else { return (0, 0) }
    var leading: CGFloat = 0
    var trailing: CGFloat = 0
    for occ in occlusionRegions where occ.width > 0 && occ.height > 0 && occ.minY < 120 {
      if occ.midX < windowSize.width * 0.4 {
        let inset = max(0, occ.maxX - safeAreaInsets.leading)
        if inset > 0 { leading = max(leading, inset + 8) }
      } else if occ.midX > windowSize.width * 0.6 {
        let inset = max(0, (windowSize.width - safeAreaInsets.trailing) - occ.minX)
        if inset > 0 { trailing = max(trailing, inset + 8) }
      }
    }
    return (leading, trailing)
  }

  // MARK: Division / Reserved Regions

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

  /// Active horizontal divisions (seam is wider than tall, e.g. Tabletop pose).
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

  /// Continuous pane containing `point` (or the largest continuous pane if unspecified).
  func continuousPane(containing point: CGPoint?) -> CGRect {
    guard let point else { return largestContinuousRect }
    if let match = continuousRegions.first(where: { $0.contains(point) }) {
      return match
    }
    return continuousRegions.min(by: {
      hypot($0.midX - point.x, $0.midY - point.y) < hypot($1.midX - point.x, $1.midY - point.y)
    }) ?? largestContinuousRect
  }

  /// Continuous pane directly adjacent to the active vertical rail (so rail popovers and `+`
  /// flyout menus never cross a vertical `.division` crease).
  var railAdjacentPane: CGRect {
    if let panes = verticalPanes {
      switch sideRailEdge {
      case .leading: return panes.left
      case .trailing: return panes.right
      case nil: return largestContinuousRect
      }
    }
    if let panes = horizontalPanes, sideRailEdge == nil {
      return panes.bottom
    }
    return usableRect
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

  var usesCompactHeight: Bool { largestContinuousRect.height < 500 }

  /// Bottom breathing clearance injected into root scroll views. Native `TabView` / `UITabBar`
  /// supplies its own bottom or side-rail safe area inset, so content only needs a light margin.
  var rootScrollBottomClearance: CGFloat {
    usesSideRail ? 16 : 20
  }

  /// Whether root screens use the shared inline title row instead of the ordinary
  /// iPhone large-title navigation bar.
  var prefersInlineTitleHeader: Bool {
    usesSideRail || AdaptiveWidthTier(width: usableWidth) != .compact || UIDevice.current.userInterfaceIdiom == .pad
  }

  /// Settings two-column groups: either width tier >= 640, or both sides of a vertical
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

  // MARK: Rect Helpers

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

/// Live measurement of the system `UITabBar` hosted by SwiftUI's native `TabView`.
struct NativeTabBarObservation: Equatable {
  var frame: CGRect? = nil
  var isVertical: Bool = false
  var isMinimized: Bool = false
  var isHidden: Bool = false
}

@MainActor
final class AdaptiveWindowModel: ObservableObject {
  @Published private(set) var geometry = AdaptiveWindowGeometry.default
  private var safeAreaInsets = EdgeInsets()
  private var uiKitSideRailEdge: AdaptiveSideRailEdge?
  private var swiftUISideRailEdge: AdaptiveSideRailEdge?
  private var publishedSideRailEdge: AdaptiveSideRailEdge?
  private var edgeClearTask: Task<Void, Never>?
  private var keyboardHeight: CGFloat = 0

  func updateTraits(edge: AdaptiveSideRailEdge?, safeAreaInsets insets: UIEdgeInsets) {
    let edgeInsets = EdgeInsets(top: insets.top, leading: insets.left, bottom: insets.bottom, trailing: insets.right)
    let insetsChanged = edgeInsets != safeAreaInsets
    if insetsChanged {
      safeAreaInsets = edgeInsets
      adaptiveLogger.notice("windowSafeArea changed t=\(Int(edgeInsets.top)) l=\(Int(edgeInsets.leading)) b=\(Int(edgeInsets.bottom)) r=\(Int(edgeInsets.trailing))")
    }
    uiKitSideRailEdge = edge
    reconcileSideRailEdge(forcePublish: insetsChanged)
  }

  func updateSwiftUIVerticalEdge(_ edge: AdaptiveSideRailEdge?) {
    guard edge != swiftUISideRailEdge else { return }
    swiftUISideRailEdge = edge
    reconcileSideRailEdge(forcePublish: false)
  }

  func updateKeyboardHeight(_ height: CGFloat) {
    let normalized = height > 2 ? height.rounded() : 0
    guard abs(normalized - keyboardHeight) >= 1 else { return }
    keyboardHeight = normalized
    publishGeometry()
  }

  private func reconcileSideRailEdge(forcePublish: Bool) {
    let resolved = swiftUISideRailEdge ?? uiKitSideRailEdge
    if let resolved {
      edgeClearTask?.cancel()
      edgeClearTask = nil
      if resolved != publishedSideRailEdge {
        publishedSideRailEdge = resolved
        adaptiveLogger.notice("verticalBarEdge changed to \(String(describing: resolved), privacy: .public)")
      }
      publishGeometry()
    } else if publishedSideRailEdge != nil {
      // During fold/rotation transitions the trait can briefly report `unspecified`.
      // Hold the side rail briefly so bar chrome does not thrash mid-animation.
      if edgeClearTask == nil {
        edgeClearTask = Task { [weak self] in
          try? await Task.sleep(for: .milliseconds(360))
          guard !Task.isCancelled, let self else { return }
          guard (self.swiftUISideRailEdge ?? self.uiKitSideRailEdge) == nil else {
            self.edgeClearTask = nil
            return
          }
          self.publishedSideRailEdge = nil
          self.edgeClearTask = nil
          adaptiveLogger.notice("verticalBarEdge changed to nil")
          self.publishGeometry()
        }
      }
      if forcePublish { publishGeometry() }
    } else if forcePublish {
      publishGeometry()
    }
  }

  private func publishGeometry() {
    var next = geometry
    next.sideRailEdge = publishedSideRailEdge
    next.safeAreaInsets = safeAreaInsets
    next.keyboardHeight = keyboardHeight
    if next != geometry {
      geometry = next
    }
  }

  func updateSnapshot(_ snapshot: AdaptiveGeometrySnapshot) {
    var next = geometry
    next.windowSize = snapshot.size
    next.safeAreaInsets = safeAreaInsets
    next.sideRailEdge = publishedSideRailEdge
    next.occlusionRegions = snapshot.occlusionRegions
    next.divisionRegions = snapshot.divisionRegions
    next.keyboardHeight = keyboardHeight
    if next != geometry {
      geometry = next
      let insets = safeAreaInsets
      let edge = publishedSideRailEdge
      let occ = snapshot.occlusionRegions.map { "\(Int($0.origin.x)),\(Int($0.origin.y)) \(Int($0.width))x\(Int($0.height))" }.joined(separator: "; ")
      let div = snapshot.divisionRegions.map { "\(Int($0.origin.x)),\(Int($0.origin.y)) \(Int($0.width))x\(Int($0.height))" }.joined(separator: "; ")
      adaptiveLogger.notice("geometry size=\(Int(snapshot.size.width))x\(Int(snapshot.size.height)) safe=(t:\(Int(insets.top)),l:\(Int(insets.leading)),b:\(Int(insets.bottom)),r:\(Int(insets.trailing))) occ=\(occ, privacy: .public) div=\(div, privacy: .public) edge=\(String(describing: edge), privacy: .public) kb=\(Int(self.keyboardHeight))")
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

// MARK: - Trait & UIKeyboardLayoutGuide Observation (iOS 16–27.3)

struct AdaptiveHostTraits: Equatable {
  var edge: AdaptiveSideRailEdge?
  var safeAreaInsets: UIEdgeInsets
}

/// Observes `UITraitCollection.verticalBarEdge` (iOS 27.1+), window safe area insets,
/// and docked software keyboard height via `UIKeyboardLayoutGuide` + keyboard frame
/// notifications intersected with the current window's bounds.
struct AdaptiveTraitObserver: UIViewRepresentable {
  var onChange: (AdaptiveHostTraits) -> Void
  var onKeyboardHeightChange: (CGFloat) -> Void

  func makeUIView(context: Context) -> ObservingView {
    let view = ObservingView()
    view.onChange = onChange
    view.onKeyboardHeightChange = onKeyboardHeightChange
    return view
  }

  func updateUIView(_ uiView: ObservingView, context: Context) {
    uiView.onChange = onChange
    uiView.onKeyboardHeightChange = onKeyboardHeightChange
    uiView.report()
  }

  final class ObservingView: UIView {
    var onChange: ((AdaptiveHostTraits) -> Void)?
    var onKeyboardHeightChange: ((CGFloat) -> Void)?

    private var lastTraits: AdaptiveHostTraits?
    private var hasReportedTraits = false
    private var lastKeyboardHeight: CGFloat = -1
    private var traitToken: Any?
    nonisolated(unsafe) private var keyboardNotificationTokens: [NSObjectProtocol] = []
    private let keyboardGuideTracker = UIView()
    private var keyboardGuideInstalled = false
    nonisolated(unsafe) private var keyboardGuideFrameObservation: NSKeyValueObservation?

    deinit {
      for token in keyboardNotificationTokens {
        NotificationCenter.default.removeObserver(token)
      }
      keyboardGuideFrameObservation?.invalidate()
    }

    override func willMove(toWindow newWindow: UIWindow?) {
      super.willMove(toWindow: newWindow)
      if newWindow == nil {
        for token in keyboardNotificationTokens {
          NotificationCenter.default.removeObserver(token)
        }
        keyboardNotificationTokens.removeAll()
        keyboardGuideFrameObservation?.invalidate()
        keyboardGuideFrameObservation = nil
      }
    }

    override func didMoveToWindow() {
      super.didMoveToWindow()
      guard window != nil else { return }
      installTraitObservationIfNeeded()
      installKeyboardObservationIfNeeded()
      report()
      reportDockedKeyboardFromGuide()
    }

    override func didMoveToSuperview() {
      super.didMoveToSuperview()
      report()
    }

    override func safeAreaInsetsDidChange() {
      super.safeAreaInsetsDidChange()
      report()
      reportDockedKeyboardFromGuide()
    }

    override func layoutSubviews() {
      super.layoutSubviews()
      report()
      reportDockedKeyboardFromGuide()
    }

    private func installTraitObservationIfNeeded() {
      guard traitToken == nil else { return }
      #if compiler(>=6.4) && !OPENLESS_PRE_DUO_SDK && !targetEnvironment(macCatalyst)
      if #available(iOS 27.1, *) {
        traitToken = registerForTraitChanges(UITraitCollection.systemTraitsAffectingVerticalBarEdge) { (view: Self, _: UITraitCollection) in
          view.report()
        }
      }
      #endif
    }

    private func installKeyboardObservationIfNeeded() {
      if !keyboardGuideInstalled {
        keyboardGuideInstalled = true
        keyboardGuideTracker.isUserInteractionEnabled = false
        keyboardGuideTracker.isHidden = true
        keyboardGuideTracker.translatesAutoresizingMaskIntoConstraints = false
        addSubview(keyboardGuideTracker)
        keyboardLayoutGuide.followsUndockedKeyboard = false
        NSLayoutConstraint.activate([
          keyboardGuideTracker.topAnchor.constraint(equalTo: keyboardLayoutGuide.topAnchor),
          keyboardGuideTracker.bottomAnchor.constraint(equalTo: keyboardLayoutGuide.bottomAnchor),
          keyboardGuideTracker.leadingAnchor.constraint(equalTo: keyboardLayoutGuide.leadingAnchor),
          keyboardGuideTracker.trailingAnchor.constraint(equalTo: keyboardLayoutGuide.trailingAnchor),
        ])
      }
      if keyboardGuideFrameObservation == nil {
        keyboardGuideFrameObservation = keyboardGuideTracker.observe(\.frame, options: [.new]) { [weak self] _, _ in
          Task { @MainActor [weak self] in
            self?.reportDockedKeyboardFromGuide()
          }
        }
      }

      guard keyboardNotificationTokens.isEmpty else { return }
      let center = NotificationCenter.default
      let names: [Notification.Name] = [
        UIResponder.keyboardWillShowNotification,
        UIResponder.keyboardWillChangeFrameNotification,
        UIResponder.keyboardWillHideNotification,
      ]
      let frameKey = UIResponder.keyboardFrameEndUserInfoKey
      for name in names {
        let hiding = name == UIResponder.keyboardWillHideNotification
        let token = center.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
          let endFrame = note.userInfo?[frameKey] as? CGRect
          Task { @MainActor [weak self] in
            self?.handleKeyboardFrame(endFrame, hiding: hiding)
          }
        }
        keyboardNotificationTokens.append(token)
      }
    }

    private func handleKeyboardFrame(_ endFrame: CGRect?, hiding: Bool) {
      if hiding {
        publishKeyboardHeight(0)
        return
      }
      guard let window, let endFrame else {
        reportDockedKeyboardFromGuide()
        return
      }
      let localFrame = window.convert(endFrame, from: nil)
      let intersection = window.bounds.intersection(localFrame)
      let isDockedAtBottom = !intersection.isNull && !intersection.isEmpty
        && abs(intersection.maxY - window.bounds.maxY) <= 44
        && intersection.height > window.safeAreaInsets.bottom + 20
      publishKeyboardHeight(isDockedAtBottom ? intersection.height : 0)
    }

    private func reportDockedKeyboardFromGuide() {
      guard let window, bounds.height > 0 else { return }
      let guideFrame = keyboardLayoutGuide.layoutFrame
      guard guideFrame.height > 0 else {
        publishKeyboardHeight(0)
        return
      }
      let safeBottom = window.safeAreaInsets.bottom
      let docked = guideFrame.height > safeBottom + 20
        && abs(guideFrame.maxY - bounds.maxY) <= 44
      publishKeyboardHeight(docked ? guideFrame.height : 0)
    }

    private func publishKeyboardHeight(_ height: CGFloat) {
      let normalized = height > 20 ? height.rounded() : 0
      guard abs(normalized - lastKeyboardHeight) >= 1 else { return }
      lastKeyboardHeight = normalized
      onKeyboardHeightChange?(normalized)
    }

    func report() {
      let edge: AdaptiveSideRailEdge?
      #if compiler(>=6.4) && !OPENLESS_PRE_DUO_SDK && !targetEnvironment(macCatalyst)
      if #available(iOS 27.1, *) {
        switch traitCollection.verticalBarEdge {
        case .leading: edge = .leading
        case .trailing: edge = .trailing
        default: edge = nil
        }
      } else {
        edge = nil
      }
      #else
      edge = nil
      #endif
      let traits = AdaptiveHostTraits(
        edge: edge,
        safeAreaInsets: window?.safeAreaInsets ?? .zero
      )
      guard !hasReportedTraits || traits != lastTraits else { return }
      hasReportedTraits = true
      lastTraits = traits
      onChange?(traits)
    }
  }
}

/// Bridges SwiftUI's native `@Environment(\.toolbarVerticalEdge)` (iOS 27.1+) into
/// `AdaptiveWindowModel` alongside UIKit's `verticalBarEdge`.
struct SwiftUIVerticalBarEdgeModifier: ViewModifier {
  let onChange: (AdaptiveSideRailEdge?) -> Void

  func body(content: Content) -> some View {
    #if compiler(>=6.4) && !OPENLESS_PRE_DUO_SDK && !targetEnvironment(macCatalyst)
    if #available(iOS 27.1, *) {
      content.background(SwiftUIVerticalEdgeProbe(onChange: onChange))
    } else {
      content
    }
    #else
    content
    #endif
  }
}

#if compiler(>=6.4) && !OPENLESS_PRE_DUO_SDK && !targetEnvironment(macCatalyst)
@available(iOS 27.1, *)
private struct SwiftUIVerticalEdgeProbe: View {
  @Environment(\.toolbarVerticalEdge) private var toolbarVerticalEdge
  let onChange: (AdaptiveSideRailEdge?) -> Void

  private var mapped: AdaptiveSideRailEdge? {
    switch toolbarVerticalEdge {
    case .leading: .leading
    case .trailing: .trailing
    case nil: nil
    }
  }

  var body: some View {
    Color.clear
      .allowsHitTesting(false)
      .accessibilityHidden(true)
      .onAppear { onChange(mapped) }
      .onChange(of: toolbarVerticalEdge) { _, _ in
        onChange(mapped)
      }
  }
}
#endif

// MARK: - Geometry Reporter (GeometryProxy.reservedRegions, iOS 27.1+)

struct AdaptiveGeometrySnapshot: Equatable {
  var size: CGSize
  var safeAreaInsets: EdgeInsets
  var occlusionRegions: [CGRect]
  var divisionRegions: [CGRect]
}

extension GeometryProxy {
  /// Reads the current window's active reserved regions when compiled with the iOS 27.1+ SDK.
  func adaptiveSnapshot() -> AdaptiveGeometrySnapshot {
    var occlusions: [CGRect] = []
    var divisions: [CGRect] = []
    #if compiler(>=6.4) && !OPENLESS_PRE_DUO_SDK && !targetEnvironment(macCatalyst)
    if #available(iOS 27.1, *) {
      occlusions = reservedRegions(kind: .occlusion).filter(\.isActive).map(\.frame)
      divisions = reservedRegions(kind: .division).filter(\.isActive).map(\.frame)
    }
    #endif
    return AdaptiveGeometrySnapshot(
      size: size,
      safeAreaInsets: safeAreaInsets,
      occlusionRegions: occlusions,
      divisionRegions: divisions
    )
  }
}

/// Attaches trailing page actions that migrate into Apple's iPhone Duo vertical side rail
/// on iOS 27.1+ (`.axisBehavior(.verticalPreferred)`), and stay in the top-trailing
/// navigation bar on horizontal-bar postures and iOS 16–26.
struct DuoPageActionToolbarModifier<Actions: View>: ViewModifier {
  let isVisible: Bool
  @ViewBuilder let actions: () -> Actions

  func body(content: Content) -> some View {
    #if compiler(>=6.4) && !OPENLESS_PRE_DUO_SDK && !targetEnvironment(macCatalyst)
    if #available(iOS 27.1, *) {
      content.toolbar {
        if isVisible {
          ToolbarItemGroup(placement: .topBarTrailing) {
            actions()
          }
          .axisBehavior(.verticalPreferred)
        }
      }
    } else {
      content.toolbar {
        if isVisible {
          ToolbarItemGroup(placement: .topBarTrailing) {
            actions()
          }
        }
      }
    }
    #else
    content.toolbar {
      if isVisible {
        ToolbarItemGroup(placement: .topBarTrailing) {
          actions()
        }
      }
    }
    #endif
  }
}

extension View {
  func duoPageActionToolbar<Actions: View>(
    isVisible: Bool = true,
    @ViewBuilder actions: @escaping () -> Actions
  ) -> some View {
    modifier(DuoPageActionToolbarModifier(isVisible: isVisible, actions: actions))
  }
}

/// Applies iOS 26+ scroll-down tab bar minimization and iOS 27.1+ automatic vertical bar
/// behavior on `TabView` while remaining cleanly source-compatible down to iOS 16.
struct NativeDuoTabBarBehaviorModifier: ViewModifier {
  func body(content: Content) -> some View {
    #if compiler(>=6.4) && !OPENLESS_PRE_DUO_SDK && !targetEnvironment(macCatalyst)
    if #available(iOS 27.1, *) {
      content
        .tabBarMinimizeBehavior(.onScrollDown)
        .toolbarVerticalBehavior(.automatic)
    } else if #available(iOS 26.0, *) {
      content
        .tabBarMinimizeBehavior(.onScrollDown)
    } else {
      content
    }
    #else
    if #available(iOS 26.0, *) {
      content
        .tabBarMinimizeBehavior(.onScrollDown)
    } else {
      content
    }
    #endif
  }
}

// MARK: - Native Tab Bar Frame Observer (Zero-Polling KVO on System `UITabBar`)

/// Locates the system `UITabBar` created by SwiftUI's native `TabView`, attaches tab
/// accessibility identifiers, and observes its visible platter frame via KVO so the
/// independent `+` button stays anchored `8pt` above the vertical rail tab pill or `8pt`
/// from the horizontal tab pill across scroll minimization, fold/unfold, and split-screen.
struct TabBarFrameObserver: UIViewRepresentable {
  var tabAccessibilityIdentifiers: [String] = []
  var onChange: (NativeTabBarObservation) -> Void

  func makeUIView(context: Context) -> ObservingView {
    let view = ObservingView()
    view.tabAccessibilityIdentifiers = tabAccessibilityIdentifiers
    view.onChange = onChange
    return view
  }

  func updateUIView(_ uiView: ObservingView, context: Context) {
    uiView.tabAccessibilityIdentifiers = tabAccessibilityIdentifiers
    uiView.onChange = onChange
    uiView.report()
  }

  final class ObservingView: UIView {
    var tabAccessibilityIdentifiers: [String] = []
    var onChange: ((NativeTabBarObservation) -> Void)?
    private var lastObservation: NativeTabBarObservation?
    private weak var observedTabBar: UITabBar?
    private weak var observedPlatter: UIView?
    nonisolated(unsafe) private var tabBarObservations: [NSKeyValueObservation] = []
    nonisolated(unsafe) private var platterObservations: [NSKeyValueObservation] = []

    deinit {
      tabBarObservations.forEach { $0.invalidate() }
      platterObservations.forEach { $0.invalidate() }
    }

    override func willMove(toWindow newWindow: UIWindow?) {
      super.willMove(toWindow: newWindow)
      if newWindow == nil {
        attachTabBarObservers(to: nil)
        attachPlatterObservers(to: nil)
      }
    }

    override func didMoveToWindow() {
      super.didMoveToWindow()
      report()
    }

    override func layoutSubviews() {
      super.layoutSubviews()
      report()
    }

    private func attachTabBarObservers(to tabBar: UITabBar?) {
      guard observedTabBar !== tabBar else { return }
      tabBarObservations.forEach { $0.invalidate() }
      tabBarObservations.removeAll()
      observedTabBar = tabBar
      guard let tabBar else { return }
      let scheduleReport: @Sendable () -> Void = { [weak self] in
        Task { @MainActor [weak self] in
          self?.report()
        }
      }
      tabBarObservations = [
        tabBar.observe(\.frame, options: [.new]) { _, _ in scheduleReport() },
        tabBar.observe(\.bounds, options: [.new]) { _, _ in scheduleReport() },
        tabBar.observe(\.center, options: [.new]) { _, _ in scheduleReport() },
        tabBar.observe(\.isHidden, options: [.new]) { _, _ in scheduleReport() },
        tabBar.observe(\.alpha, options: [.new]) { _, _ in scheduleReport() },
      ]
    }

    private func attachPlatterObservers(to platter: UIView?) {
      guard observedPlatter !== platter else { return }
      platterObservations.forEach { $0.invalidate() }
      platterObservations.removeAll()
      observedPlatter = platter
      guard let platter else { return }
      let scheduleReport: @Sendable () -> Void = { [weak self] in
        Task { @MainActor [weak self] in
          self?.report()
        }
      }
      platterObservations = [
        platter.observe(\.frame, options: [.new]) { _, _ in scheduleReport() },
        platter.observe(\.bounds, options: [.new]) { _, _ in scheduleReport() },
        platter.observe(\.center, options: [.new]) { _, _ in scheduleReport() },
      ]
    }

    func report() {
      guard let window else {
        attachTabBarObservers(to: nil)
        attachPlatterObservers(to: nil)
        publish(NativeTabBarObservation())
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
      attachTabBarObservers(to: found)

      guard let tabBar = found else {
        attachPlatterObservers(to: nil)
        publish(NativeTabBarObservation())
        return
      }

      if let items = tabBar.items, !tabAccessibilityIdentifiers.isEmpty {
        for (idx, item) in items.enumerated() where idx < tabAccessibilityIdentifiers.count {
          let expected = tabAccessibilityIdentifiers[idx]
          if item.accessibilityIdentifier != expected {
            item.accessibilityIdentifier = expected
          }
        }
      }

      let isHidden = tabBar.isHidden || tabBar.alpha <= 0.01 || tabBar.bounds.width <= 0 || tabBar.bounds.height <= 0
      if isHidden {
        attachPlatterObservers(to: nil)
        publish(NativeTabBarObservation(frame: nil, isVertical: false, isMinimized: false, isHidden: true))
        return
      }

      // Pass 1: locate the floating multi-tab Liquid Glass capsule/platter inside `UITabBar`
      // so `+` anchors directly 8pt from the visible glass capsule rather than its wrapper.
      var multiTabPlatter: UIView?
      func searchMultiTabPlatter(_ view: UIView) {
        for subview in view.subviews {
          let b = subview.bounds
          if !subview.isHidden, subview.alpha > 0.01 {
            let horizontal = b.width > 120 && b.width <= tabBar.bounds.width - 8
              && b.height >= 40 && b.height <= 96
            let vertical = b.height > 100 && b.height <= tabBar.bounds.height - 8
              && b.width >= 40 && b.width <= 96
            if horizontal || vertical {
              if let current = multiTabPlatter {
                if b.width * b.height > current.bounds.width * current.bounds.height {
                  multiTabPlatter = subview
                }
              } else {
                multiTabPlatter = subview
              }
            }
          }
          searchMultiTabPlatter(subview)
        }
      }
      searchMultiTabPlatter(tabBar)

      // Pass 2: only look for a minimized single-circle pill when no multi-tab platter exists
      // and the tab bar itself has collapsed into a compact minimized footprint.
      var platter = multiTabPlatter
      if platter == nil && (tabBar.bounds.width <= 96 && tabBar.bounds.height <= 96) {
        func searchMinimizedCircle(_ view: UIView) {
          for subview in view.subviews {
            let b = subview.bounds
            if !subview.isHidden, subview.alpha > 0.01,
               b.width >= 40 && b.width <= 72 && b.height >= 40 && b.height <= 72 && abs(b.width - b.height) <= 14
            {
              if let current = platter {
                if b.width * b.height > current.bounds.width * current.bounds.height {
                  platter = subview
                }
              } else {
                platter = subview
              }
            }
            searchMinimizedCircle(subview)
          }
        }
        searchMinimizedCircle(tabBar)
      }
      attachPlatterObservers(to: platter)

      let target = platter ?? tabBar
      let rawFrame = target.convert(target.bounds, to: window)
      let frame = CGRect(
        x: rawFrame.origin.x.rounded(),
        y: rawFrame.origin.y.rounded(),
        width: rawFrame.size.width.rounded(),
        height: rawFrame.size.height.rounded()
      )
      let isVertical = frame.height > frame.width + 12
      let isMinimized = frame.width <= 72 && frame.height <= 72
      publish(NativeTabBarObservation(
        frame: frame,
        isVertical: isVertical,
        isMinimized: isMinimized,
        isHidden: false
      ))
    }

    private func publish(_ observation: NativeTabBarObservation) {
      guard observation != lastObservation else { return }
      lastObservation = observation
      onChange?(observation)
    }
  }
}

// MARK: - Adaptive Card Columns & Division-Safe Containers

/// Reflows a single ordered list into 1–3 columns (min width 288, spacing 16) on wide
/// windows, keeps a real vertical `.division` seam intact by placing one column in each
/// pane, and gracefully drops to 1 column under Accessibility Dynamic Type sizes.
struct AdaptiveCardColumns<Item: Identifiable, Content: View>: View {
  @Environment(\.adaptiveWindow) private var geometry
  @Environment(\.dynamicTypeSize) private var dynamicTypeSize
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
      let computed = max(1, min(maxColumns, Int((contentWidth + itemSpacing) / (minItemWidth + itemSpacing))))
      let count = dynamicTypeSize.isAccessibilitySize ? 1 : computed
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

/// Constrains non-grid content (empty states, banners, forms) to the left pane when a
/// vertical division is active, so it never crosses the physical seam.
struct AdaptivePaneContainer<Content: View>: View {
  @Environment(\.adaptiveWindow) private var geometry
  var maxReadableWidth: CGFloat? = nil
  @ViewBuilder let content: () -> Content

  init(maxReadableWidth: CGFloat? = nil, @ViewBuilder content: @escaping () -> Content) {
    self.maxReadableWidth = maxReadableWidth
    self.content = content
  }

  var body: some View {
    if let panes = geometry.verticalPanes {
      let margin = geometry.pageMargin
      let paneInner = max(0, panes.left.width - 2 * margin)
      let width = maxReadableWidth.map { min(paneInner, $0) } ?? paneInner
      HStack(alignment: .top, spacing: 0) {
        content()
          .frame(width: width, alignment: .leading)
          .padding(.horizontal, margin)
        Color.clear.frame(height: 0)
      }
      .frame(maxWidth: .infinity, alignment: .leading)
    } else {
      let bound = maxReadableWidth.map { min(geometry.contentWidth, $0) } ?? geometry.contentWidth
      content()
        .padding(.horizontal, geometry.pageMargin)
        .frame(maxWidth: bound > 0 ? bound + 2 * geometry.pageMargin : .infinity)
        .frame(maxWidth: .infinity)
    }
  }
}

/// Keeps bottom floating search bars and selection docks inside the left pane on a divided
/// window and centers them at a bounded width on wide continuous windows.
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

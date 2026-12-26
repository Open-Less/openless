import CoreGraphics

/// The system-preferred edge for a vertical bar. Mirrors `UIVerticalBarEdge` / SwiftUI
/// `toolbarVerticalEdge` without leaking iOS 27.1-only types into iOS 16 deployment surfaces.
public enum AdaptiveSideRailEdge: Equatable, Sendable {
  case leading
  case trailing
}

public enum AdaptiveWidthTier: Equatable, Sendable {
  /// `< 640`: ordinary iPhone, Duo cover, narrow split.
  case compact
  /// `640...799`: Duo portrait inner display / medium split.
  case medium
  /// `>= 800`: unfolded Duo landscape, wide iPad.
  case wide

  public init(width: CGFloat) {
    if width >= 800 {
      self = .wide
    } else if width >= 640 {
      self = .medium
    } else {
      self = .compact
    }
  }
}

public struct AdaptiveSideRailLayout: Equatable, Sendable {
  public let sideRailEdge: AdaptiveSideRailEdge?
  public let usableWidth: CGFloat
  public let isPadIdiom: Bool
  public let isDockedKeyboardVisible: Bool

  public init(
    sideRailEdge: AdaptiveSideRailEdge?,
    usableWidth: CGFloat,
    isPadIdiom: Bool = false,
    isDockedKeyboardVisible: Bool = false
  ) {
    self.sideRailEdge = sideRailEdge
    self.usableWidth = usableWidth
    self.isPadIdiom = isPadIdiom
    self.isDockedKeyboardVisible = isDockedKeyboardVisible
  }

  /// Posture keeps its inline header hierarchy and focused search fields intact while a docked keyboard is up.
  public var usesSideRail: Bool { sideRailEdge != nil }

  /// Floating rail overlays (`+` button, rail safe-area width) yield while the keyboard is docked.
  public var activeSideRailEdge: AdaptiveSideRailEdge? {
    isDockedKeyboardVisible ? nil : sideRailEdge
  }

  /// Side-rail Page Action Slot toolbar items yield while the keyboard is docked so they never overlap inline search.
  public func showsPageActions(inNavigationBar: Bool = true, inSideRail: Bool = true) -> Bool {
    usesSideRail ? inSideRail && activeSideRailEdge != nil : inNavigationBar
  }

  public var prefersInlineTitleHeader: Bool {
    usesSideRail || AdaptiveWidthTier(width: usableWidth) != .compact || isPadIdiom
  }

  public var showsInlineSearchCloseButton: Bool {
    activeSideRailEdge == nil
  }
}
